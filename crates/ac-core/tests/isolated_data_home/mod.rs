#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DATA_HOME_OVERRIDE: &str = "AC_DATA_HOME";
pub const ASSIGNED_BY_A_TEST_BINARY: &str = "AC_TEST_DATA_HOME";

static CREATED_ANCHOR: OnceLock<(u32, PathBuf)> = OnceLock::new();

extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::os::raw::c_int;
}

#[used]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(target_os = "linux", link_section = ".init_array")]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
static POINT_APP_DATA_AT_A_PRIVATE_TEMP_FOLDER: extern "C" fn() = point_app_data_at_a_private_temp_folder;

extern "C" fn point_app_data_at_a_private_temp_folder() {
    if let Some(inherited) = inherited_from_a_parent_test_binary() {
        std::env::set_var(DATA_HOME_OVERRIDE, &inherited);
        return;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let anchor = base_folder().join(format!("ac-test-data-{}-{}", std::process::id(), nanos));
    let home = anchor.join("AmpleCapacity");
    if under_real_application_support(&home) {
        refuse("the private app data folder for this test binary resolved under the real Application Support");
    }
    if std::fs::create_dir_all(&anchor).is_err() {
        refuse("the private app data folder for this test binary could not be created");
    }
    std::env::set_var(DATA_HOME_OVERRIDE, &home);
    std::env::set_var(ASSIGNED_BY_A_TEST_BINARY, &home);
    if CREATED_ANCHOR.set((std::process::id(), anchor)).is_ok() {
        unsafe {
            atexit(discard_the_private_temp_folder);
        }
    }
}

extern "C" fn discard_the_private_temp_folder() {
    if let Some((creator, anchor)) = CREATED_ANCHOR.get() {
        if *creator == std::process::id() {
            let _ = anchor;
        }
    }
}

fn refuse(reason: &str) -> ! {
    eprintln!("{reason}. Refusing to run any test.");
    std::process::abort();
}

fn inherited_from_a_parent_test_binary() -> Option<PathBuf> {
    let inherited = PathBuf::from(std::env::var_os(ASSIGNED_BY_A_TEST_BINARY).filter(|value| !value.is_empty())?);
    let usable = inherited.parent().is_some_and(Path::is_dir) && !under_real_application_support(&inherited);
    usable.then_some(inherited)
}

fn base_folder() -> PathBuf {
    std::env::var_os(DATA_HOME_OVERRIDE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|chosen| !under_real_application_support(chosen))
        .and_then(|chosen| chosen.parent().map(PathBuf::from))
        .filter(|parent| parent.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

pub fn real_application_support() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library").join("Application Support"))
}

fn nearest_existing_ancestor_resolved(candidate: &Path) -> PathBuf {
    let mut missing: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = candidate.to_path_buf();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(&cursor) {
            return missing.iter().rev().fold(resolved, |path, part| path.join(part));
        }
        match (cursor.parent().map(PathBuf::from), cursor.file_name().map(|name| name.to_os_string())) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                cursor = parent;
            }
            _ => return candidate.to_path_buf(),
        }
    }
}

pub fn under_real_application_support(candidate: &Path) -> bool {
    let Some(real) = real_application_support() else {
        return false;
    };
    let resolved_real = nearest_existing_ancestor_resolved(&real);
    let resolved_candidate = nearest_existing_ancestor_resolved(candidate);
    candidate.starts_with(&real)
        || candidate.starts_with(&resolved_real)
        || resolved_candidate.starts_with(&real)
        || resolved_candidate.starts_with(&resolved_real)
}

pub fn assigned_data_home() -> PathBuf {
    PathBuf::from(std::env::var_os(DATA_HOME_OVERRIDE).expect("the test binary sets AC_DATA_HOME before any test runs"))
}
