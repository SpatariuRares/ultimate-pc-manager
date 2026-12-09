//! Linux and macOS: the folder listing with the space each file takes on
//! disk, hard links told apart by device and inode, and mounts left alone.
//! Each system gives its own mount table (see `linux.rs`, `macos.rs`).

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::{file_key, Entry, FileKey, Listing, Mounts};

/// The unit `st_blocks` counts in, whatever the filesystem's block size.
const BLOCK: u64 = 512;

/// The key of a file with hard links: its whole 64-bit device number and its
/// inode, so files of different devices never share a key.
pub(super) fn hard_link_key(dev: u64, ino: u64) -> Option<FileKey> {
    file_key(dev, ino as u128)
}

/// The listing of folder `dir` (without "." and ".."): what was read before
/// any error, incomplete when it could not be read to the end (nothing at
/// all when it could not be opened, e.g. no permission). Sizes are the
/// space allocated on disk (blocks), not the file's length, so sparse and
/// compressed files are measured as they are stored. With `links`, a file
/// with several hard links carries its device and inode (see
/// [`super::Links`]). A folder that is a mount point (another filesystem, a
/// bind mount of this one, or a pseudo one such as /proc) is reported as a
/// link, which the walk does not enter; a folder of the same filesystem is
/// entered whatever its device number (every btrfs subvolume has its own,
/// and so has a macOS firmlink into the data volume), except a `.snapshots`
/// subvolume, whose snapshots share their blocks with the files.
/// `through` follows `dir` when it is itself a link. `fail_after` makes the
/// listing fail once that many entries were read (test seam).
pub fn list(dir: &Path, through: bool, links: bool, _buf: &mut Vec<u64>, fail_after: Option<usize>, _no_ids: bool, mounts: &Mounts) -> Listing {
    list_with(dir, through, links, fail_after, mounts, &|_, md| md.dev())
}

/// [`list`] where `device` tells which device a listed path is on (test seam
/// for the fallback, which compares device numbers when the mount table is
/// not known, and for snapshots subvolumes; device numbers cannot be made to
/// differ in a test).
pub(super) fn list_with(dir: &Path, through: bool, links: bool, fail_after: Option<usize>, mounts: &Mounts, device: &dyn Fn(&Path, &Metadata) -> u64) -> Listing {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Listing::default();
    };
    // The folder's own device, for the fallback and snapshots subvolumes.
    let own = if through { std::fs::metadata(dir) } else { std::fs::symlink_metadata(dir) };
    let own = own.ok().map(|md| device(dir, &md));
    let mut entries = Vec::new();
    for e in read {
        let Ok(e) = e else {
            return Listing { entries, complete: false };
        };
        if fail_after.is_some_and(|n| entries.len() >= n) {
            return Listing { entries, complete: false };
        }
        let Ok(kind) = e.file_type() else { continue };
        let md = e.metadata().ok();
        let symlink = kind.is_symlink();
        let folder = kind.is_dir() || symlink;
        // A folder that is another mount is left alone like a link.
        let mount = kind.is_dir()
            && match mounts.is_mount(&e.path()) {
                Some(is_mount) => is_mount,
                None => md.as_ref().zip(own).is_some_and(|(md, own)| device(&e.path(), md) != own),
            };
        // So is a snapshots subvolume (snapper's /.snapshots, not mounted): its snapshots share their blocks with the files.
        let snapshots = kind.is_dir() && e.file_name() == ".snapshots" && md.as_ref().zip(own).is_some_and(|(md, own)| device(&e.path(), md) != own);
        let id = md.as_ref().filter(|md| links && !folder && md.nlink() > 1).and_then(|md| hard_link_key(md.dev(), md.ino()));
        entries.push(Entry { name: e.file_name(), folder, link: symlink || mount || snapshots, size: if folder { 0 } else { md.map_or(0, |md| md.blocks() * BLOCK) }, id });
    }
    Listing { entries, complete: true }
}
