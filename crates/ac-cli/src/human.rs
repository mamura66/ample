use std::fmt::Write as _;

use crate::scan::{CategoryReport, ScanReport};
use crate::strings::{category_display_name, ESTIMATE_CAVEAT, GET_IT_BACK, TIER_LABEL_ASK, TIER_LABEL_SAFE};

const BYTES_PER_KB: f64 = 1_000.0;
const BYTES_PER_MB: f64 = 1_000.0 * 1_000.0;
const BYTES_PER_GB: f64 = 1_000.0 * 1_000.0 * 1_000.0;

pub fn format_bytes(bytes: u64) -> String {
    let bytes_f = bytes as f64;
    if bytes_f >= BYTES_PER_GB {
        format!("{:.1} GB", bytes_f / BYTES_PER_GB)
    } else if bytes_f >= BYTES_PER_MB {
        format!("{:.1} MB", bytes_f / BYTES_PER_MB)
    } else if bytes_f >= BYTES_PER_KB {
        format!("{:.1} KB", bytes_f / BYTES_PER_KB)
    } else {
        format!("{bytes} bytes")
    }
}

pub fn render(report: &ScanReport) -> String {
    let mut out = String::new();

    let _ = writeln!(out, "AmpleCapacity scan — {}", report.volume.path);
    let _ = writeln!(out, "Profile: {}", report.profile);
    let _ = writeln!(out);

    let _ = writeln!(
        out,
        "Reclaimable: {} (Everyday {}, Developer-only {})",
        format_bytes(report.totals.reclaimable_bytes),
        format_bytes(report.totals.everyday_bytes),
        format_bytes(report.totals.developer_only_bytes),
    );

    if report.estimate_may_be_high {
        let _ = writeln!(out);
        let _ = writeln!(out, "{ESTIMATE_CAVEAT}");
    }

    let visible_categories: Vec<&CategoryReport> =
        report.categories.iter().filter(|category| category.bytes > 0).collect();

    if !visible_categories.is_empty() {
        let _ = writeln!(out);
        for category in visible_categories {
            let tier_label = if category.tier == "developer" { "developer" } else { "everyday" };
            let disposition_label = if category.disposition == "ask" { TIER_LABEL_ASK } else { TIER_LABEL_SAFE };
            let _ = writeln!(
                out,
                "{:<24} {:>10}   {:<9}   {:<7}   {} item{}",
                category_display_name(&category.id),
                format_bytes(category.bytes),
                tier_label,
                disposition_label,
                category.item_count,
                if category.item_count == 1 { "" } else { "s" },
            );
        }
    }

    let _ = writeln!(out);
    if report.unreadable.count == 0 {
        let _ = writeln!(out, "Every path in this scan was readable.");
    } else {
        let _ = writeln!(
            out,
            "{} path{} could not be read and {} left out of this total.",
            report.unreadable.count,
            if report.unreadable.count == 1 { "" } else { "s" },
            if report.unreadable.count == 1 { "was" } else { "were" },
        );
    }

    let _ = writeln!(out, "Scanned in {:.1}s.", report.duration_ms as f64 / 1_000.0);

    if report.totals.reclaimable_bytes > 0 {
        let _ = writeln!(out);
        let _ = writeln!(out, "{GET_IT_BACK}");
    }

    out
}
