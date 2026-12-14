//! The scanner: walks a folder on the calling thread and reports what it
//! finds as [`Event`]s in batches. Sizes are the space each file takes
//! on disk (allocated size, owner decision on #80), read from the
//! directory listing itself (no file is opened). Junctions (mount
//! points), symbolic links and other links are not followed and are
//! skipped silently; cloud-file (OneDrive), deduplication and
//! container-isolation folders are descended. A root that is itself a
//! link is measured through it. A file with several hard links is
//! counted once, at the first link met (see [`LINK_CAP`]).

use std::path::{Path, PathBuf};

use super::tree::Event;

/// How many events go to the sink at once.
pub const BATCH: usize = 4096;

/// One entry of a folder listing.
struct Entry {
    name: std::ffi::OsString,
    folder: bool,
    /// A folder that is a link not to follow (see [`descends`]).
    link: bool,
    /// Space taken on disk, in bytes.
    size: u64,
    /// For a file: its volume serial number and file ID (see [`Links`]),
    /// when read.
    id: Option<FileKey>,
}

/// A file's volume serial number (on Linux the whole 64-bit device number)
/// and 128-bit file ID: the same for every hard link of the file.
type FileKey = (u64, [u64; 2]);

/// How many hard-linked files a scan tracks: past it, further links are counted again and the scan says so.
pub const LINK_CAP: usize = 262_144;

/// The file key of a listed file with volume serial number `serial` and
/// file ID `id`; None for a zero or invalid ID (FILE_INVALID_FILE_ID),
/// which some file systems give: such a file is never deduplicated.
#[allow(dead_code)]
fn file_key(serial: u64, id: u128) -> Option<FileKey> {
    (id != 0 && id != u64::MAX as u128 && id != u128::MAX).then(|| (serial, [id as u64, (id >> 64) as u64]))
}

/// How many independently locked parts the met files are split into, so
/// the listers seldom wait for each other.
const SHARDS: usize = 64;

/// The files met so far, shared by the listers. No directory listing
/// gives a file's link count, and asking it per file doubled the scan
/// time of C:\Windows (#232), so every file's ID is remembered: one met
/// again is a further hard link and adds nothing, so a hard-linked file
/// counts at its first link. At most [`LINK_CAP`] hard-linked files are tracked; past that their
/// further links are counted again and the scan says so.
///
/// Memory: [`LINK_CAP`] bounds only the tracked hard-linked files; every
/// file met is remembered, so the memory grows with the files scanned.
/// A file of the walk's volume with a 64-bit ID (NTFS) is remembered by
/// that ID alone, exactly: measured 19.5 bytes per file, about 78 MB for
/// the 4 million files of a full C: (69 bytes, 278 MB, with whole keys
/// behind one lock); others (another volume, a 128-bit ReFS ID) keep
/// their whole key. The listers lock only the part holding the file.
struct Links {
    cap: usize,
    /// The volume serial number of the walk's first file met.
    volume: std::sync::OnceLock<u64>,
    /// The files met, split by file ID.
    shards: Box<[std::sync::Mutex<Shard>]>,
    /// How many hard-linked files are tracked.
    tracked: std::sync::atomic::AtomicUsize,
    /// The tracking limit was reached.
    full: std::sync::atomic::AtomicBool,
}

/// One part of the files met.
#[derive(Default)]
struct Shard {
    /// Files of the walk's volume with a 64-bit ID, by that ID.
    near: Met<u64>,
    /// Any other file, by its whole key.
    far: Met<FileKey>,
}

/// Files met, and those of them that are tracked hard-linked files.
struct Met<K> {
    all: std::collections::HashSet<K, Mix>,
    tracked: std::collections::HashSet<K, Mix>,
}

impl<K> Default for Met<K> {
    fn default() -> Self {
        Met { all: Default::default(), tracked: Default::default() }
    }
}

impl<K: std::hash::Hash + Eq + Copy> Met<K> {
    /// Whether this link of `key` is counted: the first one met, or a
    /// further one of a file `track` could not start tracking.
    fn counts(&mut self, key: K, track: impl FnOnce() -> bool) -> bool {
        if self.all.insert(key) {
            return true;
        }
        if self.tracked.contains(&key) {
            return false;
        }
        if track() {
            self.tracked.insert(key);
            return false;
        }
        true
    }
}

/// A fast hash for file IDs (the SplitMix64 finaliser), which needs no
/// protection against chosen keys.
type Mix = std::hash::BuildHasherDefault<MixHasher>;

#[derive(Default)]
struct MixHasher(u64);

impl std::hash::Hasher for MixHasher {
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = self.finish().rotate_left(17) ^ n;
    }
}

impl Links {
    fn new(cap: usize) -> Links {
        Links {
            cap,
            volume: Default::default(),
            shards: (0..SHARDS).map(|_| Default::default()).collect(),
            tracked: Default::default(),
            full: Default::default(),
        }
    }

    /// Whether this link of the file `id` is counted: the first one met,
    /// or any further one once the tracking is full. Reaching the limit
    /// adds [`Event::HardLinkLimit`] to `events`, once per walk.
    fn counts(&self, id: FileKey, events: &mut Vec<Event>) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let (serial, [low, high]) = id;
        // Every decision about one file is taken under its shard's lock.
        let mut shard = self.shards[low as usize % SHARDS].lock().unwrap_or_else(|e| e.into_inner());
        let track = || {
            if self.tracked.fetch_update(SeqCst, SeqCst, |n| (n < self.cap).then_some(n + 1)).is_ok() {
                return true;
            }
            if !self.full.swap(true, SeqCst) {
                events.push(Event::HardLinkLimit);
            }
            false
        };
        if high == 0 && *self.volume.get_or_init(|| serial) == serial {
            shard.near.counts(low, track)
        } else {
            shard.far.counts(id, track)
        }
    }
}

/// A folder that could not be listed: [`Event::Denied`] when access was
/// denied (readable only by the system), else [`Event::Unreadable`]. Asked
/// once more only for such a folder, so the walk does not slow down.
fn unreadable(dir: PathBuf) -> Event {
    match std::fs::read_dir(crate::long_path::long_path(&dir)) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Event::Denied(dir),
        _ => Event::Unreadable(dir),
    }
}

/// How many threads list folders at once. Listing is mostly system
/// calls, so several listers keep the disk and the cores busy where one
/// waits on each folder in turn (measured on C:\Windows, see the
/// architecture notes).
pub const WORKERS: usize = 4;

/// How many folder listings may wait for the calling thread at once.
/// Past that the listers wait too, so a slow sink holds the walk back
/// instead of letting its results pile up in memory.
pub const PENDING: usize = 64;

/// Walks `root`, handing the files found and the folders that could not
/// be listed to `sink` (on the calling thread) in batches of up to
/// [`BATCH`] events (up to [`PENDING`] listings wait for a slow `sink`;
/// then the listers wait too). [`WORKERS`] threads list the folders, at a lower
/// CPU priority so the rest of the PC (and the app's own page) comes
/// first. Each checks `keep_going` before each folder (which may wait
/// there, for a pause) and the walk stops, reporting nothing more, once
/// it is false. Folders that are links are skipped (see [`descends`]);
/// `root` itself is listed through its link when it is one.
pub fn walk(root: &Path, keep_going: &(dyn Fn() -> bool + Sync), sink: &mut dyn FnMut(Vec<Event>)) {
    walk_with(WORKERS, root, keep_going, sink);
}

/// The folders still to list and how many listers are busy: the walk
/// ends when both are none.
struct Queue {
    folders: Vec<PathBuf>,
    busy: usize,
    stopped: bool,
}

/// [`walk`] with `workers` listing threads. Bench seam.
pub fn walk_with(workers: usize, root: &Path, keep_going: &(dyn Fn() -> bool + Sync), sink: &mut dyn FnMut(Vec<Event>)) {
    walk_links(workers, Some(LINK_CAP), root, keep_going, sink);
}

/// [`walk_with`] tracking at most `cap` hard-linked files, or reading no
/// link counts at all (each link counted, as before #232) when None.
/// Test and bench seam.
pub fn walk_links(workers: usize, cap: Option<usize>, root: &Path, keep_going: &(dyn Fn() -> bool + Sync), sink: &mut dyn FnMut(Vec<Event>)) {
    walk_faulty(workers, cap, Faults::default(), root, keep_going, sink);
}

/// [`walk`] where the listing of folder `dir` fails once `after` entries
/// were read, as a disk or network error part-way would. Test seam.
#[cfg(test)]
pub fn walk_failing(dir: &Path, after: usize, root: &Path, keep_going: &(dyn Fn() -> bool + Sync), sink: &mut dyn FnMut(Vec<Event>)) {
    walk_faulty(WORKERS, Some(LINK_CAP), Faults { fail: Some((dir.to_path_buf(), after)), ..Faults::default() }, root, keep_going, sink);
}

/// [`walk`] on a volume that rejects the listing with file IDs, as FAT
/// and some network or virtual drives do. Test seam.
#[cfg(test)]
pub fn walk_without_file_ids(root: &Path, keep_going: &(dyn Fn() -> bool + Sync), sink: &mut dyn FnMut(Vec<Event>)) {
    walk_faulty(WORKERS, Some(LINK_CAP), Faults { no_ids: true, ..Faults::default() }, root, keep_going, sink);
}

/// [`walk`] where `mounts` are the machine's mount points. Test seam (a
/// mount cannot be made in a test).
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
pub fn walk_with_mounts(mounts: Mounts, root: &Path, sink: &mut dyn FnMut(Vec<Event>)) {
    walk_faulty(WORKERS, Some(LINK_CAP), Faults { mounts: Some(mounts), ..Faults::default() }, root, &|| true, sink);
}

/// Failures injected into a walk (test seams).
#[derive(Clone, Default)]
struct Faults {
    /// The listing of this folder fails once that many entries were read
    /// (see [`walk_failing`]).
    fail: Option<(PathBuf, usize)>,
    /// Every listing with file IDs is rejected (see [`walk_without_file_ids`]).
    no_ids: bool,
    /// The mount points the walk keeps out of, instead of the machine's (see [`walk_with_mounts`]).
    mounts: Option<Mounts>,
}

/// [`walk_links`] with optional injected failures (see [`Faults`]).
fn walk_faulty(workers: usize, cap: Option<usize>, faults: Faults, root: &Path, keep_going: &(dyn Fn() -> bool + Sync), sink: &mut dyn FnMut(Vec<Event>)) {
    use std::sync::{mpsc, Condvar, Mutex};
    let faults = &faults;
    let links = cap.map(Links::new);
    let links = links.as_ref();
    let mounts = std::sync::Arc::new(faults.mounts.clone().unwrap_or_else(system::mounts).for_root(root));
    let mounts = &mounts;
    let queue = Mutex::new(Queue { folders: vec![root.to_path_buf()], busy: 0, stopped: false });
    let wake = Condvar::new();
    // Each listed folder's events, from the listers to this thread; a
    // lister waits when [`PENDING`] listings are already waiting.
    let (tx, rx) = mpsc::sync_channel::<Vec<Event>>(PENDING);
    std::thread::scope(|scope| {
        for _ in 0..workers.max(1) {
            let (tx, queue, wake) = (tx.clone(), &queue, &wake);
            scope.spawn(move || {
                lower_priority();
                let mut lister = Lister { links: links.is_some(), faults: faults.clone(), mounts: mounts.clone(), ..Lister::default() };
                loop {
                    let dir = {
                        let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if q.stopped {
                                return;
                            }
                            if let Some(dir) = q.folders.pop() {
                                q.busy += 1;
                                break dir;
                            }
                            if q.busy == 0 {
                                wake.notify_all();
                                return;
                            }
                            q = wake.wait(q).unwrap_or_else(|e| e.into_inner());
                        }
                    };
                    let go = keep_going();
                    let mut events = Vec::new();
                    let mut found = Vec::new();
                    if go {
                        let listing = lister.list(&dir, dir.as_path() == root);
                        for e in listing.entries {
                            let path = dir.join(&e.name);
                            if !e.folder {
                                // A further link of a file already counted adds nothing.
                                if let (Some(id), Some(links)) = (e.id, links) {
                                    if !links.counts(id, &mut events) {
                                        continue;
                                    }
                                }
                                events.push(Event::File(path, e.size));
                            } else if !e.link {
                                found.push(path);
                            }
                        }
                        // What was read before an error is kept; the folder
                        // still counts as unreadable.
                        if !listing.complete {
                            events.push(unreadable(dir));
                        }
                    }
                    let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                    q.busy -= 1;
                    if !go {
                        q.stopped = true;
                    }
                    if q.stopped {
                        wake.notify_all();
                        return;
                    }
                    let more = found.len();
                    q.folders.append(&mut found);
                    let ended = q.folders.is_empty() && q.busy == 0;
                    drop(q);
                    // Wake as many idle listers as there are new folders
                    // (all of them when the walk ended, so they leave).
                    if ended || more > 1 {
                        wake.notify_all();
                    } else if more == 1 {
                        wake.notify_one();
                    }
                    if !events.is_empty() && tx.send(events).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tx);
        let mut batch = Vec::with_capacity(BATCH);
        for events in rx {
            if queue.lock().unwrap_or_else(|e| e.into_inner()).stopped {
                return;
            }
            for e in events {
                batch.push(e);
                if batch.len() >= BATCH {
                    sink(std::mem::replace(&mut batch, Vec::with_capacity(BATCH)));
                }
            }
        }
        if !batch.is_empty() && !queue.lock().unwrap_or_else(|e| e.into_inner()).stopped {
            sink(batch);
        }
    });
}

/// Whether the scan descends into a folder whose reparse tag is `tag`.
/// Mount points (junctions), symbolic links and any other tag are not
/// followed: the same data would be measured twice or the walk could
/// loop. Cloud files (OneDrive and other sync providers), deduplication and container isolation are
/// descended, since what they hold locally is stored on this disk.
#[allow(dead_code)]
fn descends(tag: u32) -> bool {
    /// IO_REPARSE_TAG_DEDUP.
    const DEDUP: u32 = 0x8000_0013;
    /// IO_REPARSE_TAG_WCI and IO_REPARSE_TAG_WCI_1.
    const CONTAINER: [u32; 2] = [0x8000_0018, 0x9000_1018];
    /// IO_REPARSE_TAG_CLOUD; IO_REPARSE_TAG_CLOUD_1..F set bits 12-15.
    const CLOUD: u32 = 0x9000_001A;
    const CLOUD_MASK: u32 = 0xFFFF_0FFF;
    tag == DEDUP || CONTAINER.contains(&tag) || tag & CLOUD_MASK == CLOUD
}


/// Lowers the calling thread's CPU priority (below normal) for the rest
/// of its life. Its I/O priority stays normal: Windows background mode
/// (THREAD_MODE_BACKGROUND_BEGIN), used before, also drops I/O to "very
/// low", which the system throttles behind any other disk work.
fn lower_priority() {
    system::lower_priority()
}

/// A folder's listing: the entries read and whether it was read to the
/// end. One that fails part-way keeps what was read; one that cannot be
/// opened has no entries. Either way an incomplete folder is unreadable.
#[derive(Default)]
struct Listing {
    entries: Vec<Entry>,
    complete: bool,
}

/// Lists folders, reusing one buffer for the listings.
#[derive(Default)]
struct Lister {
    #[allow(dead_code)]
    buf: Vec<u64>,
    /// Reads each file's ID (see [`Entry::id`]).
    links: bool,
    /// Failures injected (test seams).
    faults: Faults,
    /// Where the scan's filesystems are mounted (see [`Mounts`]).
    mounts: std::sync::Arc<Mounts>,
}

impl Lister {
    /// The listing of folder `dir` (without "." and ".."). `through` opens
    /// `dir` through its link when it is one (the scan's root).
    fn list(&mut self, dir: &Path, through: bool) -> Listing {
        let fail_after = self.faults.fail.as_ref().filter(|(d, _)| d == dir).map(|(_, n)| *n);
        list(dir, through, self.links, &mut self.buf, fail_after, self.faults.no_ids, &self.mounts)
    }
}

/// The listing of folder `dir` (without "." and ".."): what was read before any error,
/// incomplete when it could not be read to the end (nothing at all when it
/// could not be opened). `through` opens `dir` following its link, otherwise the
/// folder itself is opened. With `links`, each file's identity is kept too (see
/// [`Links`]). `buf` is the reusable read buffer. `fail_after` makes the listing
/// fail once that many entries were read, `no_ids` makes the class with file IDs
/// rejected (test seams). `mounts` tells which folders are mounts of other
/// filesystems (Linux and macOS; Windows ignores it).
use system::list;

/// The mount points of the system a scan runs on: a folder that is one is
/// another filesystem (or a pseudo one such as /proc), and the walk does not
/// enter it. Linux and macOS fill it; on Windows it stays empty.
#[derive(Clone, Default)]
pub struct Mounts {
    /// The mount points; None when the mount table could not be read.
    points: Option<std::collections::HashSet<PathBuf>>,
    /// The whole table (Linux): which filesystem each mount comes from and
    /// what part of it it shows (see [`Mounts::for_root`]).
    table: Vec<crate::disks::mounts::MountPoint>,
}

impl Mounts {
    /// The mounts listed by these mount points.
    #[allow(dead_code)]
    pub fn of(points: impl IntoIterator<Item = String>) -> Self {
        Mounts { points: Some(points.into_iter().map(PathBuf::from).collect()), table: Vec::new() }
    }

    /// The mounts of a mount table, with what each shows.
    #[allow(dead_code)]
    pub fn of_table(table: Vec<crate::disks::mounts::MountPoint>) -> Self {
        Mounts { points: Some(table.iter().map(|m| PathBuf::from(&m.path)).collect()), table }
    }

    /// The mounts a walk of `root` keeps out of: all of them, except the
    /// mounts of `root`'s own filesystem that show a part of it the walk
    /// would not reach otherwise. A btrfs installation mounts its
    /// subvolumes beside each other (`@` at /, `@home` at /home), so a
    /// scan of / measures the whole drive only by entering them. A mount
    /// of a part already walked (a bind mount, the same subvolume mounted
    /// twice) stays out, so no file is counted twice, and so do snapshots,
    /// which share their blocks with the files they keep.
    fn for_root(mut self, root: &Path) -> Self {
        // When a path is mounted twice, the last mount hides the first.
        let mut table: Vec<&crate::disks::mounts::MountPoint> = Vec::new();
        for m in &self.table {
            table.retain(|t| t.path != m.path);
            table.push(m);
        }
        let depth = |m: &crate::disks::mounts::MountPoint| Path::new(&m.path).components().count();
        let Some(own) = table.iter().filter(|m| root.starts_with(&m.path)).max_by_key(|m| depth(m)) else { return self };
        let mut walked = vec![Path::new(&own.part)];
        let mut beside: Vec<_> = table.iter().filter(|m| m.key == own.key && m.path != own.path && Path::new(&m.path).starts_with(root) && !is_snapshots(m)).collect();
        // Closest to the root first, in table order.
        beside.sort_by_key(|m| depth(m));
        for m in beside {
            let part = Path::new(&m.part);
            if walked.iter().any(|w| part.starts_with(w)) {
                continue;
            }
            walked.push(part);
            if let Some(points) = &mut self.points {
                points.remove(Path::new(&m.path));
            }
        }
        self
    }

    /// Whether `path` is a mount point; None when the mount table is not known.
    #[allow(dead_code)]
    fn is_mount(&self, path: &Path) -> Option<bool> {
        self.points.as_ref().map(|p| p.contains(path))
    }
}

/// Whether a mount holds snapshots (snapper's `.snapshots`, `@snapshots`).
fn is_snapshots(m: &crate::disks::mounts::MountPoint) -> bool {
    [&m.path, &m.part].iter().any(|p| Path::new(p).file_name().is_some_and(|n| n == ".snapshots" || n == "@snapshots"))
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[allow(dead_code)]
mod portable;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

#[cfg(test)]
pub(super) mod tests;
