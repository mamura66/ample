use rayon::Scope;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
#[cfg(unix)]
use std::time::Duration;
use std::time::SystemTime;

#[cfg(windows)]
mod windows_identity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Directory,
    Symlink,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: EntryKind,
    pub(crate) size_on_disk: u64,
    pub(crate) apparent_size: u64,
    pub device: u64,
    pub inode: u64,
    pub nlink: u64,
    pub mtime: SystemTime,
}

impl Entry {
    pub(crate) fn apparent_size(&self) -> u64 {
        self.apparent_size
    }

    pub(crate) fn size_on_disk(&self) -> u64 {
        self.size_on_disk
    }
}

#[derive(Debug, Clone)]
pub struct UnreadablePath {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SizeTotals {
    pub on_disk: u64,
    pub apparent: u64,
}

impl SizeTotals {
    pub fn apparent_minus_on_disk(self) -> i128 {
        i128::from(self.apparent) - i128::from(self.on_disk)
    }
}

#[derive(Debug, Default)]
pub struct WalkResult {
    pub entries: Vec<Entry>,
    pub unreadable: Vec<UnreadablePath>,
    pub cloud_only: Vec<PathBuf>,
    pub other_device: Vec<PathBuf>,
}

pub fn is_cloud_only(st_flags: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        st_flags & crate::cloud_files::SF_DATALESS != 0
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = st_flags;
        false
    }
}

#[cfg(target_os = "macos")]
fn st_flags_of(meta: &fs::Metadata) -> u32 {
    use std::os::macos::fs::MetadataExt as MacMetadataExt;
    meta.st_flags()
}

#[cfg(not(target_os = "macos"))]
fn st_flags_of(_meta: &fs::Metadata) -> u32 {
    0
}

pub fn hold_cloud_content_in_place() {
    #[cfg(target_os = "macos")]
    crate::cloud_files::hold_dataless_in_place();
}

fn cloud_safe_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .thread_name(|index| format!("ac-walk-{index}"))
            .start_handler(|_| hold_cloud_content_in_place())
            .build()
            .ok()
    })
    .as_ref()
}

const BESIDE_SCANS_THREADS: usize = 4;

fn beside_scans_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(BESIDE_SCANS_THREADS)
            .thread_name(|index| format!("ac-walk-beside-{index}"))
            .start_handler(|_| hold_cloud_content_in_place())
            .build()
            .ok()
    })
    .as_ref()
}

impl WalkResult {
    pub fn deduplicated_size_on_disk(&self) -> u64 {
        self.deduplicated_totals().on_disk
    }

    pub fn deduplicated_totals(&self) -> SizeTotals {
        deduplicated_totals_per_bucket(vec![((), self.entries.iter().collect::<Vec<_>>())])
            .into_iter()
            .next()
            .map(|(_, totals)| totals)
            .unwrap_or_default()
    }
}

pub struct SubtreeMember<'a, K> {
    pub entry: &'a Entry,
    pub root_key: Option<K>,
}

pub type RootedSubtree<'a, K> = ((&'a Entry, K), Vec<&'a Entry>);

pub fn group_into_roots<'a, K>(
    mut members: Vec<SubtreeMember<'a, K>>,
) -> Vec<RootedSubtree<'a, K>> {
    members.sort_by(|left, right| left.entry.path.cmp(&right.entry.path));

    let mut roots: Vec<RootedSubtree<'a, K>> = Vec::new();
    let mut current_root: Option<(&'a Entry, K)> = None;
    let mut current_bucket: Vec<&'a Entry> = Vec::new();

    for member in members {
        let belongs_to_current = current_root
            .as_ref()
            .map(|(root, _)| member.entry.path.starts_with(&root.path))
            .unwrap_or(false);
        if belongs_to_current {
            current_bucket.push(member.entry);
            continue;
        }
        if let Some(root) = current_root.take() {
            roots.push((root, std::mem::take(&mut current_bucket)));
        }
        if let Some(key) = member.root_key {
            current_root = Some((member.entry, key));
            current_bucket.push(member.entry);
        }
    }

    if let Some(root) = current_root.take() {
        roots.push((root, current_bucket));
    }
    roots
}

fn spine_to_excluded(root: &Path, excluded_beneath: &[&Path]) -> HashSet<PathBuf> {
    let mut spine: HashSet<PathBuf> = HashSet::new();
    spine.insert(root.to_path_buf());
    for excluded in excluded_beneath {
        let mut ancestor = excluded.parent();
        while let Some(directory) = ancestor {
            if !directory.starts_with(root) || !spine.insert(directory.to_path_buf()) {
                break;
            }
            ancestor = directory.parent();
        }
    }
    spine
}

fn split_one_root<'a, K: Clone>(
    key: K,
    bucket: Vec<&'a Entry>,
    spine: &HashSet<PathBuf>,
    excluded_beneath: &[&Path],
) -> Vec<RootedSubtree<'a, K>> {
    let retained = |entry: &&'a Entry| {
        !spine.contains(entry.path.as_path())
            && !excluded_beneath.iter().any(|excluded| entry.path.starts_with(excluded))
    };

    let mut heads: Vec<&'a Entry> = bucket
        .iter()
        .copied()
        .filter(retained)
        .filter(|entry| entry.path.parent().is_some_and(|parent| spine.contains(parent)))
        .collect();
    heads.sort_by(|left, right| left.path.cmp(&right.path));

    heads
        .into_iter()
        .map(|head| {
            let members: Vec<&'a Entry> = bucket
                .iter()
                .copied()
                .filter(retained)
                .filter(|entry| entry.path.starts_with(&head.path))
                .collect();
            ((head, key.clone()), members)
        })
        .collect()
}

pub fn split_roots_around_excluded<'a, K: Clone>(
    roots: Vec<RootedSubtree<'a, K>>,
    excluded: &[&Path],
) -> Vec<RootedSubtree<'a, K>> {
    if excluded.is_empty() {
        return roots;
    }

    let mut split: Vec<RootedSubtree<'a, K>> = Vec::with_capacity(roots.len());
    for ((root, key), bucket) in roots {
        if excluded.contains(&root.path.as_path()) {
            continue;
        }
        let beneath: Vec<&Path> = excluded
            .iter()
            .copied()
            .filter(|path| path.starts_with(&root.path))
            .collect();
        if beneath.is_empty() {
            split.push(((root, key), bucket));
            continue;
        }
        let spine = spine_to_excluded(&root.path, &beneath);
        split.extend(split_one_root(key, bucket, &spine, &beneath));
    }
    split
}

pub fn size_on_disk_deduped_per_bucket<K>(buckets: Vec<(K, Vec<&Entry>)>) -> Vec<(K, u64)> {
    deduplicated_totals_per_bucket(buckets)
        .into_iter()
        .map(|(key, totals)| (key, totals.on_disk))
        .collect()
}

pub fn deduplicated_totals_per_bucket<K>(buckets: Vec<(K, Vec<&Entry>)>) -> Vec<(K, SizeTotals)> {
    let mut flattened: Vec<(usize, &Entry)> = Vec::new();
    for (bucket_index, (_, entries)) in buckets.iter().enumerate() {
        for entry in entries {
            flattened.push((bucket_index, entry));
        }
    }
    flattened.sort_by(|a, b| a.1.path.cmp(&b.1.path));

    let mut running = DeduplicatedTotals::across(buckets.len());
    for (bucket_index, entry) in flattened {
        running.include(bucket_index, entry);
    }

    buckets.into_iter().zip(running.finish()).map(|((key, _), totals)| (key, totals)).collect()
}

#[derive(Clone)]
struct LinkedClaim {
    path: PathBuf,
    device: u64,
    inode: u64,
    totals: SizeTotals,
}

#[derive(Clone)]
pub struct BucketTally {
    unlinked: SizeTotals,
    linked: Vec<LinkedClaim>,
}

pub fn tally_buckets<K>(buckets: Vec<(K, Vec<&Entry>)>) -> Vec<(K, BucketTally)> {
    buckets
        .into_iter()
        .map(|(key, entries)| {
            let mut tally = BucketTally { unlinked: SizeTotals::default(), linked: Vec::new() };
            for entry in entries {
                let totals =
                    SizeTotals { on_disk: entry.size_on_disk, apparent: entry.apparent_size };
                if entry.nlink > 1 {
                    tally.linked.push(LinkedClaim {
                        path: entry.path.clone(),
                        device: entry.device,
                        inode: entry.inode,
                        totals,
                    });
                } else {
                    charge(&mut tally.unlinked, totals);
                }
            }
            (key, tally)
        })
        .collect()
}

pub fn settle_tallies<K>(tallies: Vec<(K, BucketTally)>) -> Vec<(K, SizeTotals)> {
    let mut claims: Vec<(usize, LinkedClaim)> = Vec::new();
    let mut keyed: Vec<(K, SizeTotals)> = Vec::with_capacity(tallies.len());
    for (bucket_index, (key, tally)) in tallies.into_iter().enumerate() {
        claims.extend(tally.linked.into_iter().map(|claim| (bucket_index, claim)));
        keyed.push((key, tally.unlinked));
    }
    claims.sort_by(|left, right| left.1.path.cmp(&right.1.path));
    let mut claimed: HashSet<(u64, u64)> = HashSet::new();
    for (bucket_index, claim) in claims {
        if claimed.insert((claim.device, claim.inode)) {
            charge(&mut keyed[bucket_index].1, claim.totals);
        }
    }
    keyed
}

fn charge(bucket: &mut SizeTotals, totals: SizeTotals) {
    bucket.on_disk += totals.on_disk;
    bucket.apparent = bucket.apparent.saturating_add(totals.apparent);
}

#[derive(Clone, Copy)]
struct InodeClaim {
    bucket: usize,
    totals: SizeTotals,
}

pub(crate) struct DeduplicatedTotals {
    buckets: Vec<SizeTotals>,
    claimed: HashMap<(u64, u64), InodeClaim>,
}

impl DeduplicatedTotals {
    pub(crate) fn across(buckets: usize) -> DeduplicatedTotals {
        DeduplicatedTotals {
            buckets: vec![SizeTotals::default(); buckets],
            claimed: HashMap::new(),
        }
    }

    pub(crate) fn include(&mut self, bucket: usize, entry: &Entry) {
        let totals =
            SizeTotals { on_disk: entry.size_on_disk, apparent: entry.apparent_size };
        if entry.nlink > 1 {
            self.claimed
                .entry((entry.device, entry.inode))
                .or_insert(InodeClaim { bucket, totals });
            return;
        }
        charge(&mut self.buckets[bucket], totals);
    }

    pub(crate) fn charge_settled(&mut self, bucket: usize, totals: SizeTotals) {
        charge(&mut self.buckets[bucket], totals);
    }

    pub(crate) fn absorb(&mut self, bucket: usize, other: DeduplicatedTotals) {
        for totals in other.buckets {
            charge(&mut self.buckets[bucket], totals);
        }
        for (inode, claim) in other.claimed {
            self.claimed.entry(inode).or_insert(InodeClaim { bucket, totals: claim.totals });
        }
    }

    pub(crate) fn finish(mut self) -> Vec<SizeTotals> {
        for claim in self.claimed.values() {
            charge(&mut self.buckets[claim.bucket], claim.totals);
        }
        self.buckets
    }
}

#[derive(Default)]
pub struct BytesSeen {
    on_disk: u64,
    linked: HashSet<(u64, u64)>,
}

impl BytesSeen {
    pub fn include(&mut self, entry: &Entry) {
        if entry.nlink > 1 && !self.linked.insert((entry.device, entry.inode)) {
            return;
        }
        self.on_disk = self.on_disk.saturating_add(entry.size_on_disk);
    }

    pub fn on_disk(&self) -> u64 {
        self.on_disk
    }
}

pub const READ_DIR_ATTEMPT_LIMIT: u32 = 4;

pub const INTERRUPTED_BEYOND_RETRY: &str = "interrupted-beyond-retry";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadRetry {
    Again,
    Record,
}

pub fn retry_of_failed_read(err: &io::Error, attempts_made: u32) -> ReadRetry {
    if err.kind() == io::ErrorKind::Interrupted && attempts_made < READ_DIR_ATTEMPT_LIMIT {
        ReadRetry::Again
    } else {
        ReadRetry::Record
    }
}

fn reason_of_failed_read(err: &io::Error, attempts_made: u32) -> String {
    if err.kind() == io::ErrorKind::Interrupted {
        format!("{INTERRUPTED_BEYOND_RETRY} x{attempts_made}: {err}")
    } else {
        err.to_string()
    }
}

fn retrying_read<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut attempts_made = 0;
    loop {
        attempts_made += 1;
        match attempt() {
            Ok(value) => return Ok(value),
            Err(err) => {
                if retry_of_failed_read(&err, attempts_made) == ReadRetry::Again {
                    continue;
                }
                return Err(io::Error::new(err.kind(), reason_of_failed_read(&err, attempts_made)));
            }
        }
    }
}

pub fn read_dir_retrying_io<T>(
    path: &Path,
    mut open: impl FnMut(&Path) -> io::Result<T>,
) -> io::Result<T> {
    retrying_read(|| open(path))
}

pub fn dir_entries_retrying<T, I>(listing: I) -> io::Result<Vec<T>>
where
    I: IntoIterator<Item = io::Result<T>>,
{
    let mut items = listing.into_iter();
    let mut collected = Vec::new();
    while let Some(item) = retrying_read(|| items.next().transpose())? {
        collected.push(item);
    }
    Ok(collected)
}

pub fn read_dir_retrying<T>(
    path: &Path,
    open: impl FnMut(&Path) -> io::Result<T>,
) -> Result<T, String> {
    read_dir_retrying_io(path, open).map_err(|err| err.to_string())
}

const ENTRIES_PER_HANDOFF: usize = 64;

pub(crate) trait WalkSink: Sync {
    fn found(&self, entries: Vec<Entry>, unreadable: Vec<UnreadablePath>);
    fn stopped(&self) -> bool { false }
    fn cloud_only(&self, _paths: Vec<PathBuf>) {}
    fn other_device(&self, _paths: Vec<PathBuf>) {}
}

struct ObservedWalk<F, C> {
    state: WalkState,
    count: std::sync::atomic::AtomicU64,
    progress: F,
    cancelled: C,
}

impl<F: Fn(&Path, u64, &[Entry]) + Sync, C: Fn() -> bool + Sync> WalkSink for ObservedWalk<F, C> {
    fn found(&self, entries: Vec<Entry>, unreadable: Vec<UnreadablePath>) {
        let count = self.count.fetch_add(entries.len() as u64, std::sync::atomic::Ordering::Relaxed) + entries.len() as u64;
        if let Some(entry) = entries.last() { (self.progress)(&entry.path, count, &entries); }
        self.state.found(entries, unreadable);
    }
    fn stopped(&self) -> bool { (self.cancelled)() }
    fn cloud_only(&self, paths: Vec<PathBuf>) { self.state.cloud_only(paths); }
    fn other_device(&self, paths: Vec<PathBuf>) { self.state.other_device(paths); }
}

pub fn walk_observed(root: &Path, progress: impl Fn(&Path, u64, &[Entry]) + Sync, cancelled: impl Fn() -> bool + Sync) -> WalkResult {
    let sink = ObservedWalk { state: WalkState::default(), count: std::sync::atomic::AtomicU64::new(0), progress, cancelled };
    walk_into(root, &sink);
    sink.state.into_result()
}

#[derive(Default)]
struct WalkState {
    entries: Mutex<Vec<Entry>>,
    unreadable: Mutex<Vec<UnreadablePath>>,
    cloud_only: Mutex<Vec<PathBuf>>,
    other_device: Mutex<Vec<PathBuf>>,
}

impl WalkState {
    fn into_result(self) -> WalkResult {
        WalkResult {
            entries: self.entries.into_inner().unwrap(),
            unreadable: self.unreadable.into_inner().unwrap(),
            cloud_only: self.cloud_only.into_inner().unwrap(),
            other_device: self.other_device.into_inner().unwrap(),
        }
    }
}

impl WalkSink for WalkState {
    fn found(&self, entries: Vec<Entry>, unreadable: Vec<UnreadablePath>) {
        if !entries.is_empty() {
            self.entries.lock().unwrap().extend(entries);
        }
        if !unreadable.is_empty() {
            self.unreadable.lock().unwrap().extend(unreadable);
        }
    }
    fn cloud_only(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.cloud_only.lock().unwrap().extend(paths);
        }
    }
    fn other_device(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() {
            self.other_device.lock().unwrap().extend(paths);
        }
    }
}

#[cfg(unix)]
fn entry_from_metadata(path: PathBuf, meta: &fs::Metadata) -> io::Result<Entry> {
    let file_type = meta.file_type();
    let kind = if file_type.is_symlink() {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let mtime_secs = meta.mtime().max(0) as u64;
    let mtime_nanos = meta.mtime_nsec().max(0) as u32;
    Ok(Entry {
        path,
        kind,
        size_on_disk: meta.blocks() * 512,
        apparent_size: meta.len(),
        device: meta.dev(),
        inode: meta.ino(),
        nlink: meta.nlink(),
        mtime: SystemTime::UNIX_EPOCH + Duration::new(mtime_secs, mtime_nanos),
    })
}

#[cfg(windows)]
fn entry_from_metadata(path: PathBuf, meta: &fs::Metadata) -> io::Result<Entry> {
    let reparse_point = windows_identity::is_reparse_point(meta);
    let kind = if reparse_point {
        EntryKind::Symlink
    } else if meta.file_type().is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let identity = windows_identity::identity(&path)?;
    let allocated = if reparse_point {
        0
    } else {
        windows_identity::allocated_bytes(&path).unwrap_or_else(|_| meta.len())
    };
    Ok(Entry {
        path,
        kind,
        size_on_disk: allocated,
        apparent_size: meta.len(),
        device: identity.device,
        inode: identity.inode,
        nlink: identity.nlink,
        mtime: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
    })
}

pub fn entry_at(path: &Path) -> io::Result<Entry> {
    let meta = fs::symlink_metadata(path)?;
    entry_from_metadata(path.to_path_buf(), &meta)
}

pub fn walk(root: &Path) -> WalkResult {
    let state = WalkState::default();
    walk_into(root, &state);
    state.into_result()
}

pub fn walk_beside_scans(root: &Path) -> WalkResult {
    let state = WalkState::default();
    walk_into_pool(root, &state, beside_scans_pool());
    state.into_result()
}

pub(crate) fn walk_into<S: WalkSink>(root: &Path, sink: &S) {
    walk_into_pool(root, sink, cloud_safe_pool());
}

fn walk_into_pool<S: WalkSink>(root: &Path, sink: &S, pool: Option<&'static rayon::ThreadPool>) {
    if sink.stopped() { return; }
    let root_meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) => {
            sink.found(
                Vec::new(),
                vec![UnreadablePath { path: root.to_path_buf(), reason: err.to_string() }],
            );
            return;
        }
    };

    let root_entry = match entry_from_metadata(root.to_path_buf(), &root_meta) {
        Ok(entry) => entry,
        Err(err) => {
            sink.found(
                Vec::new(),
                vec![UnreadablePath { path: root.to_path_buf(), reason: err.to_string() }],
            );
            return;
        }
    };

    let root_device = root_entry.device;
    let root_is_cloud_only = is_cloud_only(st_flags_of(&root_meta));
    let root_is_directory = root_entry.kind == EntryKind::Directory;
    sink.found(vec![root_entry], Vec::new());
    if root_is_cloud_only {
        sink.cloud_only(vec![root.to_path_buf()]);
        return;
    }

    if root_is_directory {
        let walk_root = || {
            rayon::scope(|scope| {
                walk_dir(root.to_path_buf(), root_device, sink, scope);
            });
        };
        match pool {
            Some(pool) => pool.install(walk_root),
            None => walk_root(),
        }
    }
}

fn walk_dir<'scope, S: WalkSink>(
    dir: PathBuf,
    root_device: u64,
    sink: &'scope S,
    scope: &Scope<'scope>,
) {
    if sink.stopped() { return; }
    let read_dir = match read_dir_retrying(&dir, |path: &Path| fs::read_dir(path)) {
        Ok(read_dir) => read_dir,
        Err(reason) => {
            sink.found(Vec::new(), vec![UnreadablePath { path: dir, reason }]);
            return;
        }
    };

    let mut local_entries = Vec::new();
    let mut local_unreadable = Vec::new();
    let mut local_cloud_only = Vec::new();
    let mut local_other_device = Vec::new();
    let mut subdirs = Vec::new();

    for item in read_dir {
        if sink.stopped() { break; }
        let dir_entry = match item {
            Ok(dir_entry) => dir_entry,
            Err(err) => {
                local_unreadable.push(UnreadablePath {
                    path: dir.clone(),
                    reason: err.to_string(),
                });
                continue;
            }
        };

        let path = dir_entry.path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) => {
                local_unreadable.push(UnreadablePath {
                    path,
                    reason: err.to_string(),
                });
                continue;
            }
        };

        let entry = match entry_from_metadata(path.clone(), &meta) {
            Ok(entry) => entry,
            Err(err) => {
                local_unreadable.push(UnreadablePath {
                    path,
                    reason: err.to_string(),
                });
                continue;
            }
        };

        if entry.device != root_device {
            local_other_device.push(path);
            continue;
        }

        let cloud_only = is_cloud_only(st_flags_of(&meta));
        let should_recurse = entry.kind == EntryKind::Directory && !cloud_only;
        local_entries.push(entry);

        if cloud_only {
            local_cloud_only.push(path);
        } else if should_recurse {
            subdirs.push(path);
        }

        if local_entries.len() + local_unreadable.len() >= ENTRIES_PER_HANDOFF {
            sink.found(
                std::mem::take(&mut local_entries),
                std::mem::take(&mut local_unreadable),
            );
        }
    }

    sink.found(local_entries, local_unreadable);
    sink.cloud_only(local_cloud_only);
    sink.other_device(local_other_device);

    for subdir in subdirs {
        if sink.stopped() { break; }
        scope.spawn(move |inner_scope| {
            walk_dir(subdir, root_device, sink, inner_scope);
        });
    }
}

pub fn stays_inside(path: &Path, root: &Path) -> bool {
    if !path.starts_with(root) {
        return false;
    }
    let Some(parent) = path.parent() else { return false };
    let (Ok(real_parent), Ok(real_root)) = (parent.canonicalize(), root.canonicalize()) else {
        return false;
    };
    real_parent.starts_with(&real_root)
}
