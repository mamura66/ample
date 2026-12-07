use std::ffi::CString;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub struct VolumeUsage {
    pub total_bytes: u64,
    pub free_bytes: u64,
}

pub fn volume_usage(path: &Path) -> VolumeUsage {
    statvfs_bytes(path).unwrap_or(VolumeUsage {
        total_bytes: 0,
        free_bytes: 0,
    })
}

fn statvfs_bytes(path: &Path) -> io::Result<VolumeUsage> {
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a nul byte"))?;
    let mut stat = MaybeUninit::<libc::statvfs>::uninit();
    let result = unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    let block_size = stat.f_frsize as u64;
    Ok(VolumeUsage {
        total_bytes: block_size * stat.f_blocks as u64,
        free_bytes: block_size * stat.f_bavail as u64,
    })
}
