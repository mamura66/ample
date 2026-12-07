use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, Prefix};
use std::ptr;

type Handle = *mut c_void;

const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
const FILE_READ_ATTRIBUTES: u32 = 0x0000_0080;
const FILE_SHARE_READ_WRITE_DELETE: u32 = 0x0000_0007;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const INVALID_FILE_SIZE: u32 = 0xFFFF_FFFF;
const NO_ERROR: i32 = 0;
const VERBATIM_PREFIX_THRESHOLD: usize = 248;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Filetime {
    low_date_time: u32,
    high_date_time: u32,
}

#[repr(C)]
#[derive(Default)]
struct ByHandleFileInformation {
    file_attributes: u32,
    creation_time: Filetime,
    last_access_time: Filetime,
    last_write_time: Filetime,
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    file_index_high: u32,
    file_index_low: u32,
}

extern "system" {
    fn CreateFileW(
        file_name: *const u16,
        desired_access: u32,
        share_mode: u32,
        security_attributes: *mut c_void,
        creation_disposition: u32,
        flags_and_attributes: u32,
        template_file: Handle,
    ) -> Handle;
    fn GetFileInformationByHandle(file: Handle, information: *mut ByHandleFileInformation) -> i32;
    fn CloseHandle(object: Handle) -> i32;
    fn GetCompressedFileSizeW(file_name: *const u16, file_size_high: *mut u32) -> u32;
}

pub(crate) struct FileIdentity {
    pub device: u64,
    pub inode: u64,
    pub nlink: u64,
}

pub(crate) fn is_reparse_point(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

pub(crate) fn identity(path: &Path) -> io::Result<FileIdentity> {
    let wide = wide_path(path);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ_WRITE_DELETE,
            ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }

    let mut information = ByHandleFileInformation::default();
    let queried = unsafe { GetFileInformationByHandle(handle, &mut information) };
    let query_error = io::Error::last_os_error();
    unsafe {
        CloseHandle(handle);
    }
    if queried == 0 {
        return Err(query_error);
    }

    Ok(FileIdentity {
        device: u64::from(information.volume_serial_number),
        inode: (u64::from(information.file_index_high) << 32)
            | u64::from(information.file_index_low),
        nlink: u64::from(information.number_of_links),
    })
}

pub(crate) fn allocated_bytes(path: &Path) -> io::Result<u64> {
    let wide = wide_path(path);
    let mut high = 0u32;
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE {
        let error = io::Error::last_os_error();
        if error.raw_os_error().unwrap_or(NO_ERROR) != NO_ERROR {
            return Err(error);
        }
    }
    Ok((u64::from(high) << 32) | u64::from(low))
}

fn wide_path(path: &Path) -> Vec<u16> {
    let mut encoded: Vec<u16> = if accepts_verbatim_prefix(path) {
        let mut prefixed: Vec<u16> = r"\\?\".encode_utf16().collect();
        prefixed.extend(path.as_os_str().encode_wide());
        prefixed
    } else {
        path.as_os_str().encode_wide().collect()
    };
    encoded.push(0);
    encoded
}

fn accepts_verbatim_prefix(path: &Path) -> bool {
    if path.as_os_str().len() < VERBATIM_PREFIX_THRESHOLD {
        return false;
    }
    let mut components = path.components();
    let drive = matches!(
        components.next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
    );
    let drive_rooted = drive && matches!(components.next(), Some(Component::RootDir));
    drive_rooted && components.all(|component| matches!(component, Component::Normal(_)))
}
