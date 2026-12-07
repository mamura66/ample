use ac_core::catalog::Catalog;
use ac_core::scan::{self, ScanEnvironment};
use ac_core::time::rfc3339_utc_now;
use ac_core::walker::{self, WalkResult};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::strings::{clear_line, scanning_line};
use crate::volume::volume_usage;

pub use ac_core::scan::{CategoryReport, ScanReport};

pub fn walk_with_progress(root: PathBuf, show_progress: bool) -> WalkResult {
    if !show_progress {
        return walker::walk(&root);
    }
    let display_path = root.to_string_lossy().into_owned();
    let started = Instant::now();
    let handle = std::thread::spawn(move || walker::walk(&root));
    let mut last_line_width = 0usize;
    while !handle.is_finished() {
        let line = scanning_line(&display_path, started.elapsed().as_secs_f64());
        last_line_width = line.chars().count().saturating_sub(1);
        eprint!("{line}");
        let _ = io::stderr().flush();
        std::thread::sleep(Duration::from_millis(200));
    }
    let result = handle.join().unwrap_or_default();
    eprint!("{}", clear_line(last_line_width));
    let _ = io::stderr().flush();
    result
}

pub fn perform_scan(root: &Path, catalog: &Catalog, walk_result: &WalkResult, duration_ms: u64) -> ScanReport {
    let usage = volume_usage(root);
    scan::build_report(
        root,
        walk_result,
        catalog,
        ScanEnvironment {
            scanned_at: rfc3339_utc_now(),
            volume_total_bytes: usage.total_bytes,
            volume_free_bytes: usage.free_bytes,
            duration_ms,
        },
    )
}
