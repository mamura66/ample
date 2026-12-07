use std::path::PathBuf;

pub const DATA_HOME_OVERRIDE: &str = "AC_DATA_HOME";
pub const APP_DATA_FOLDER: &str = "AmpleCapacity Z";
pub const VOLUME_DATA_FOLDER: &str = ".amplecapacity-z";
pub const ORIGINAL_APP_DATA_FOLDER: &str = "AmpleCapacity";
pub const ORIGINAL_VOLUME_DATA_FOLDER: &str = ".amplecapacity";

static ON_ORIGINAL_FOLDERS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

pub fn use_original_app_folders() {
    let _ = ON_ORIGINAL_FOLDERS.set(true);
}

fn on_original_folders() -> bool {
    ON_ORIGINAL_FOLDERS.get().copied().unwrap_or(false)
}

pub fn app_data_folder() -> &'static str {
    if on_original_folders() { ORIGINAL_APP_DATA_FOLDER } else { APP_DATA_FOLDER }
}

pub fn volume_data_folder() -> &'static str {
    if on_original_folders() { ORIGINAL_VOLUME_DATA_FOLDER } else { VOLUME_DATA_FOLDER }
}

#[cfg(unix)]
fn home_from_user_database() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut buffer: Vec<libc::c_char> = vec![0; 16 * 1024];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    let status = unsafe { libc::getpwuid_r(libc::getuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    let bytes = unsafe { std::ffi::CStr::from_ptr(entry.pw_dir) }.to_bytes();
    if bytes.is_empty() || bytes[0] != b'/' {
        return None;
    }
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

#[cfg(not(unix))]
fn home_from_user_database() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()).map(PathBuf::from)
}

pub fn user_home() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, feature = "env-overrides"))]
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(home));
    }
    home_from_user_database()
}

pub fn app_data_home() -> Option<PathBuf> {
    #[cfg(any(debug_assertions, feature = "env-overrides"))]
    if let Some(chosen) = std::env::var_os(DATA_HOME_OVERRIDE).filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(chosen));
    }
    user_home().map(|home| home.join("Library").join("Application Support").join(app_data_folder()))
}

pub fn original_app_data_home() -> Option<PathBuf> {
    user_home().map(|home| home.join("Library").join("Application Support").join(ORIGINAL_APP_DATA_FOLDER))
}

fn names_original_volume_folder(path: &std::path::Path) -> bool {
    path.components().any(|part| part.as_os_str() == ORIGINAL_VOLUME_DATA_FOLDER)
}

fn resolved_through_parent(path: &std::path::Path) -> Option<PathBuf> {
    let canonical_parent = std::fs::canonicalize(path.parent()?).ok()?;
    Some(canonical_parent.join(path.file_name()?))
}

pub fn touches_original_app_data(path: &std::path::Path) -> bool {
    let mut originals: Vec<PathBuf> = Vec::new();
    if let Some(original) = original_app_data_home() {
        if let Ok(canonical) = std::fs::canonicalize(&original) {
            originals.push(canonical);
        }
        originals.push(original);
    }
    let mut candidates = vec![path.to_path_buf()];
    if let Some(resolved) = resolved_through_parent(path) {
        candidates.push(resolved);
    }
    candidates.iter().any(|candidate| {
        names_original_volume_folder(candidate)
            || originals.iter().any(|original| candidate.starts_with(original) || original.starts_with(candidate))
    })
}

pub fn app_data_anchor() -> Option<PathBuf> {
    app_data_home().and_then(|home| home.parent().map(PathBuf::from))
}

pub fn os_string_from_stored(bytes: &[u8]) -> Option<std::ffi::OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(std::ffi::OsStr::from_bytes(bytes).to_os_string())
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes).ok().map(std::ffi::OsString::from)
    }
}
