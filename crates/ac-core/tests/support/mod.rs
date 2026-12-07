#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct Fixture {
    root: PathBuf,
}

impl Fixture {
    pub fn new(label: &str) -> Fixture {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let serial = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "ac-core-test-{}-{}-{}-{}",
            label,
            std::process::id(),
            nanos,
            serial
        ));
        fs::create_dir_all(&root).unwrap();
        Fixture { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn dir(&self, relative: &str) -> PathBuf {
        let path = self.root.join(relative);
        fs::create_dir_all(&path).unwrap();
        path
    }

    pub fn file(&self, relative: &str, bytes: usize) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, vec![b'a'; bytes]).unwrap();
        path
    }

    pub fn sparse_file(&self, relative: &str, apparent_len: u64) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let handle = fs::File::create(&path).unwrap();
        handle.set_len(apparent_len).unwrap();
        handle.sync_all().unwrap();
        path
    }

    pub fn hard_link(&self, existing: &Path, relative: &str) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::hard_link(existing, &path).unwrap();
        path
    }

    pub fn symlink(&self, target: &Path, relative: &str) -> PathBuf {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        std::os::unix::fs::symlink(target, &path).unwrap();
        path
    }

    pub fn deny_all(&self, path: &Path) {
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        restore_permissions(&self.root);
    }
}

fn restore_permissions(path: &Path) {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(_) => return,
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_dir() {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
        if let Ok(read_dir) = fs::read_dir(path) {
            for child in read_dir.filter_map(|item| item.ok()) {
                restore_permissions(&child.path());
            }
        }
    }
}

pub type DirListing = Vec<std::io::Result<PathBuf>>;

pub fn read_dir_paths(path: &Path) -> std::io::Result<DirListing> {
    Ok(fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.path())).collect())
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}
