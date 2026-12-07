use crate::age::SubtreeMtimes;
use crate::catalog::{Catalog, Disposition, PathKeys, Rule, Tier};
use crate::time::rfc3339_utc_at;
use crate::walker::{self, BucketTally, Entry, SubtreeMember, WalkResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
pub struct ScanReport {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "scannedAt")]
    pub scanned_at: String,
    pub volume: VolumeReport,
    pub profile: String,
    #[serde(rename = "estimateMayBeHigh")]
    pub estimate_may_be_high: bool,
    pub totals: Totals,
    pub categories: Vec<CategoryReport>,
    pub items: Vec<ItemReport>,
    pub unreadable: UnreadableReport,
    #[serde(rename = "durationMs")]
    pub duration_ms: u64,
}

#[derive(Serialize, Deserialize)]
pub struct VolumeReport {
    pub path: String,
    #[serde(rename = "totalBytes")]
    pub total_bytes: u64,
    #[serde(rename = "freeBytes")]
    pub free_bytes: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Totals {
    #[serde(rename = "everydayBytes")]
    pub everyday_bytes: u64,
    #[serde(rename = "developerOnlyBytes")]
    pub developer_only_bytes: u64,
    #[serde(rename = "reclaimableBytes")]
    pub reclaimable_bytes: u64,
}

#[derive(Serialize, Deserialize)]
pub struct CategoryReport {
    pub id: String,
    pub tier: String,
    pub disposition: String,
    pub bytes: u64,
    #[serde(rename = "itemCount")]
    pub item_count: usize,
}

#[derive(Serialize, Deserialize)]
pub struct ItemReport {
    #[serde(rename = "ruleId")]
    pub rule_id: String,
    pub path: String,
    pub bytes: u64,
    pub disposition: String,
    #[serde(rename = "lastUsed")]
    pub last_used: Option<String>,
    #[serde(rename = "regenerateCost")]
    pub regenerate_cost: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct CategorySubtotal {
    pub id: String,
    #[serde(rename = "bytesSoFar")]
    pub bytes_so_far: u64,
}

pub fn category_subtotals(report: &ScanReport) -> Vec<CategorySubtotal> {
    let mut subtotals: Vec<CategorySubtotal> = report
        .categories
        .iter()
        .map(|category| CategorySubtotal {
            id: category.id.clone(),
            bytes_so_far: category.bytes,
        })
        .collect();
    subtotals.sort_by(|left, right| left.id.cmp(&right.id));
    subtotals
}

#[derive(Serialize, Deserialize)]
pub struct UnreadableReport {
    pub count: usize,
}

pub struct ScanEnvironment {
    pub scanned_at: String,
    pub volume_total_bytes: u64,
    pub volume_free_bytes: u64,
    pub duration_ms: u64,
}

pub fn tier_str(tier: Tier) -> &'static str {
    match tier {
        Tier::Everyday => "everyday",
        Tier::Developer => "developer",
    }
}

fn disposition_str(disposition: Disposition) -> &'static str {
    match disposition {
        Disposition::Safe => "safe",
        Disposition::Ask => "ask",
        Disposition::Never => "never",
    }
}

type BucketKey = (usize, PathBuf, Option<SystemTime>);

#[derive(Clone)]
pub struct PartialReport {
    matched_rules: Vec<usize>,
    trailing_rules: Vec<usize>,
    buckets: Vec<(BucketKey, BucketTally)>,
}

fn paths_excluded_by_rules<'a>(
    catalog: &Catalog,
    rule_indices: &[usize],
    entries: &'a [Entry],
) -> HashMap<usize, Vec<&'a Path>> {
    let mut excluded: HashMap<usize, Vec<&'a Path>> = HashMap::new();
    if rule_indices.is_empty() {
        return excluded;
    }
    for entry in entries {
        let keys = PathKeys::of(&entry.path);
        for &rule_index in rule_indices {
            if catalog.rule_excludes_keys(rule_index, &keys) {
                excluded.entry(rule_index).or_default().push(entry.path.as_path());
            }
        }
    }
    excluded
}

pub fn partial_report(entries: &[Entry], catalog: &Catalog) -> PartialReport {
    let mut rule_groups: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for entry in entries {
        if let Some(rule) = catalog.match_path(&entry.path) {
            if rule.disposition == Disposition::Never {
                continue;
            }
            rule_groups.entry(rule.id.as_str()).or_default().push(entry);
        }
    }

    let mut grouped: Vec<(usize, &Rule, Vec<&Entry>)> = Vec::new();
    for (rule_index, rule) in catalog.rules().iter().enumerate() {
        match rule_groups.remove(rule.id.as_str()) {
            Some(group) if !group.is_empty() => grouped.push((rule_index, rule, group)),
            _ => continue,
        }
    }
    if grouped.is_empty() {
        return PartialReport { matched_rules: Vec::new(), trailing_rules: Vec::new(), buckets: Vec::new() };
    }

    let excluding: Vec<usize> = grouped
        .iter()
        .filter(|(_, rule, _)| !rule.exclude.is_empty())
        .map(|(rule_index, _, _)| *rule_index)
        .collect();
    let mut excluded_by_rule = paths_excluded_by_rules(catalog, &excluding, entries);
    let subtree_mtimes = SubtreeMtimes::from_entries(entries);
    let mut matched_rules: Vec<usize> = Vec::with_capacity(grouped.len());
    let mut buckets: Vec<(BucketKey, Vec<&Entry>)> = Vec::new();

    for (rule_index, _, group) in grouped {
        matched_rules.push(rule_index);
        let members = group
            .into_iter()
            .map(|entry| SubtreeMember { entry, root_key: Some(()) })
            .collect();
        let excluded = excluded_by_rule.remove(&rule_index).unwrap_or_default();
        let roots = walker::split_roots_around_excluded(walker::group_into_roots(members), &excluded);
        for ((root, ()), bucket) in roots {
            let measured_from = subtree_mtimes.newest_at_or_below(&root.path);
            buckets.push(((rule_index, root.path.clone(), measured_from), bucket));
        }
    }

    PartialReport { matched_rules, trailing_rules: Vec::new(), buckets: walker::tally_buckets(buckets) }
}

pub fn build_report(
    root: &Path,
    walk_result: &WalkResult,
    catalog: &Catalog,
    environment: ScanEnvironment,
) -> ScanReport {
    let mut partial = partial_report(&walk_result.entries, catalog);

    if !walk_result.entries.iter().any(|entry| entry.path == root) {
        if let Some((rule_index, rule)) = catalog.match_path_indexed(root) {
            if rule.disposition != Disposition::Never {
                partial.trailing_rules.push(rule_index);
                let measured_from = SubtreeMtimes::from_entries(&walk_result.entries).newest_at_or_below(root);
                partial.buckets.extend(walker::tally_buckets(vec![(
                    (rule_index, root.to_path_buf(), measured_from),
                    Vec::new(),
                )]));
            }
        }
    }

    assemble_report(root, vec![partial], catalog, walk_result.unreadable.len(), environment)
}

pub fn assemble_report(
    root: &Path,
    partials: Vec<PartialReport>,
    catalog: &Catalog,
    unreadable_count: usize,
    environment: ScanEnvironment,
) -> ScanReport {
    let rules = catalog.rules();
    let mut matched: Vec<usize> = Vec::new();
    let mut trailing: Vec<usize> = Vec::new();
    let mut tallies: Vec<(BucketKey, BucketTally)> = Vec::new();
    for partial in partials {
        matched.extend(partial.matched_rules);
        trailing.extend(partial.trailing_rules);
        tallies.extend(partial.buckets);
    }
    matched.sort_unstable();
    matched.dedup();

    let mut category_tier: HashMap<&str, Tier> = HashMap::new();
    let mut category_has_ask: HashMap<&str, bool> = HashMap::new();
    for rule_index in matched.into_iter().chain(trailing) {
        let rule = &rules[rule_index];
        category_tier.entry(rule.category.as_str()).or_insert(rule.tier);
        if rule.disposition == Disposition::Ask {
            category_has_ask.insert(rule.category.as_str(), true);
        }
    }

    let mut items: Vec<ItemReport> = Vec::new();
    let mut category_bytes: HashMap<&str, u64> = HashMap::new();
    let mut category_item_count: HashMap<&str, usize> = HashMap::new();
    let mut everyday_bytes: u64 = 0;
    let mut developer_only_bytes: u64 = 0;

    for ((rule_index, root_path, measured_from), totals) in walker::settle_tallies(tallies) {
        let rule = &rules[rule_index];
        let bytes = totals.on_disk;
        items.push(ItemReport {
            rule_id: rule.id.clone(),
            path: root_path.to_string_lossy().into_owned(),
            bytes,
            disposition: disposition_str(rule.disposition).to_string(),
            last_used: measured_from.and_then(rfc3339_utc_at),
            regenerate_cost: rule.explain.regenerate_cost.clone(),
        });
        *category_bytes.entry(rule.category.as_str()).or_insert(0) += bytes;
        *category_item_count.entry(rule.category.as_str()).or_insert(0) += 1;
        match rule.tier {
            Tier::Everyday => everyday_bytes += bytes,
            Tier::Developer => developer_only_bytes += bytes,
        }
    }

    items.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));

    let mut categories: Vec<CategoryReport> = category_bytes
        .into_iter()
        .map(|(id, bytes)| {
            let tier = *category_tier.get(id).unwrap_or(&Tier::Everyday);
            let disposition = if *category_has_ask.get(id).unwrap_or(&false) { "ask" } else { "safe" };
            CategoryReport {
                id: id.to_string(),
                tier: tier_str(tier).to_string(),
                disposition: disposition.to_string(),
                bytes,
                item_count: *category_item_count.get(id).unwrap_or(&0),
            }
        })
        .collect();
    categories.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.id.cmp(&b.id)));

    let reclaimable_bytes = everyday_bytes + developer_only_bytes;

    ScanReport {
        schema_version: SCHEMA_VERSION,
        scanned_at: environment.scanned_at,
        volume: VolumeReport {
            path: root.to_string_lossy().into_owned(),
            total_bytes: environment.volume_total_bytes,
            free_bytes: environment.volume_free_bytes,
        },
        profile: if developer_only_bytes > 0 { "developer".to_string() } else { "everyday".to_string() },
        estimate_may_be_high: reclaimable_bytes > 0,
        totals: Totals {
            everyday_bytes,
            developer_only_bytes,
            reclaimable_bytes,
        },
        categories,
        items,
        unreadable: UnreadableReport {
            count: unreadable_count,
        },
        duration_ms: environment.duration_ms,
    }
}
