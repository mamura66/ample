use crate::walker::Entry;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Default)]
pub struct SubtreeMtimes {
    newest: HashMap<PathBuf, SystemTime>,
}

impl SubtreeMtimes {
    pub fn from_entries(entries: &[Entry]) -> Self {
        let mut newest: HashMap<PathBuf, SystemTime> = HashMap::new();
        for entry in entries {
            let mut cursor = Some(entry.path.as_path());
            while let Some(path) = cursor {
                match newest.get(path) {
                    Some(existing) if *existing >= entry.mtime => break,
                    _ => {
                        newest.insert(path.to_path_buf(), entry.mtime);
                    }
                }
                cursor = path.parent();
            }
        }
        SubtreeMtimes { newest }
    }

    pub fn from_newest(newest: impl IntoIterator<Item = (PathBuf, SystemTime)>) -> Self {
        SubtreeMtimes { newest: newest.into_iter().collect() }
    }

    pub fn newest_at_or_below(&self, path: &Path) -> Option<SystemTime> {
        self.newest.get(path).copied()
    }
}
