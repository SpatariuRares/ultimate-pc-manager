//! Linux: the shared Unix listing (see `unix.rs`) with the mount table
//! read from /proc.

use super::Mounts;
pub use super::unix::list;
#[cfg(test)]
use super::unix::{hard_link_key, list_with};

/// The mount points of this machine, read from its mount table.
pub fn mounts() -> Mounts {
    match crate::disks::mounts::mount_table(&crate::fs_root::FsRoot::system()) {
        Some(table) => Mounts::of_table(table),
        None => Mounts::default(),
    }
}

/// Lowers the calling thread's CPU priority: not changed on this system yet.
pub fn lower_priority() {}

#[cfg(test)]
mod tests {
    use super::super::tests::TempTree;
    use super::super::{walk, Event};
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// The files found under `root` with their sizes, and the folders that could not be read.
    fn scan(root: &std::path::Path) -> (BTreeMap<String, u64>, Vec<PathBuf>) {
        let (mut found, mut skipped) = (BTreeMap::new(), Vec::new());
        walk(root, &|| true, &mut |events| {
            for e in events {
                match e {
                    Event::File(p, size) => {
                        found.insert(p.strip_prefix(root).unwrap().to_string_lossy().into_owned(), size);
                    }
                    Event::Unreadable(p) | Event::Denied(p) => skipped.push(p),
                    Event::HardLinkLimit => {}
                }
            }
        });
        (found, skipped)
    }

    #[test]
    fn a_hard_linked_file_is_counted_once() {
        let t = TempTree::new("linux-links");
        t.file("a/data.bin", 20_000);
        t.hard_link("b/again.bin", "a/data.bin");
        t.hard_link("c/third.bin", "a/data.bin");
        t.file("c/other.bin", 5_000);
        let (found, skipped) = scan(&t.0);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.contains_key("c/other.bin"));
        assert_eq!(found.keys().filter(|k| k.ends_with("data.bin") || k.ends_with("again.bin") || k.ends_with("third.bin")).count(), 1, "{found:?}");
        assert!(skipped.is_empty());
    }

    #[test]
    fn a_file_is_measured_by_the_space_it_takes_not_its_length() {
        let t = TempTree::new("linux-sparse");
        // 100 MB long, nothing written: a sparse file takes (almost) no space.
        let f = std::fs::File::create(t.0.join("sparse.img")).unwrap();
        f.set_len(100_000_000).unwrap();
        drop(f);
        // A file that needs blocks on every filesystem (not a few bytes that may live in the inode).
        t.file("dense.bin", 1_000_000);
        let (found, _) = scan(&t.0);
        assert!(found["sparse.img"] < 1_000_000, "{found:?}");
        // The written file takes real space, in whole blocks (a compressing filesystem may take less than its length).
        assert!(found["dense.bin"] > found["sparse.img"] && found["dense.bin"] % 512 == 0, "{found:?}");
    }

    #[test]
    fn a_folder_that_cannot_be_read_is_skipped_and_the_scan_goes_on() {
        use std::os::unix::fs::PermissionsExt;
        let t = TempTree::new("linux-denied");
        t.file("open/a.bin", 4_000);
        t.file("closed/secret.bin", 4_000);
        t.file("z.bin", 4_000);
        let closed = t.0.join("closed");
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        // A superuser reads it anyway: nothing to test then.
        let readable = std::fs::read_dir(&closed).is_ok();
        let (found, skipped) = scan(&t.0);
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();
        if readable {
            return;
        }
        assert_eq!(found.keys().cloned().collect::<Vec<_>>(), ["open/a.bin", "z.bin"]);
        assert_eq!(skipped, [closed]);
    }

    use super::super::Mounts;
    use super::{hard_link_key, list_with};

    /// The device of a path as the seam reports it: the real one, plus one for each folder in `other`.
    fn on_devices<'a>(other: &'a [&'a std::path::Path]) -> impl Fn(&std::path::Path, &std::fs::Metadata) -> u64 + 'a {
        move |p, md| {
            use std::os::unix::fs::MetadataExt;
            md.dev() + other.iter().any(|o| p.ends_with(o)) as u64
        }
    }

    #[test]
    fn a_folder_listed_as_a_mount_point_is_not_entered() {
        let t = TempTree::new("linux-mount");
        t.file("home/a.bin", 4_000);
        t.file("mnt/other-disk/b.bin", 4_000);
        t.file("mnt/plain/c.bin", 4_000);
        // The table in the format of /proc/self/mountinfo, read the way the scan reads it.
        let table = format!("40 1 8:1 / {}/mnt/other-disk rw - ext4 /dev/sda1 rw\n", t.0.display());
        let mounts = Mounts::of_table(crate::disks::mounts::mount_table_in(&table));
        let list = list_with(&t.0.join("mnt"), false, false, None, &mounts, &on_devices(&[]));
        assert!(list.complete);
        let by = |name: &str| list.entries.iter().find(|e| e.name == name).unwrap();
        assert!(by("other-disk").folder && by("other-disk").link, "a mount is left alone like a link");
        assert!(by("plain").folder && !by("plain").link, "another folder is entered");
    }

    #[test]
    fn a_folder_on_another_device_that_is_not_a_mount_point_is_entered() {
        // A btrfs subvolume has a device number of its own but is part of the filesystem.
        let t = TempTree::new("linux-subvolume");
        t.file("data/sub/a.bin", 4_000);
        let mounts = Mounts::of(Vec::new());
        let list = list_with(&t.0.join("data"), false, false, None, &mounts, &on_devices(&[std::path::Path::new("data/sub")]));
        let sub = list.entries.iter().find(|e| e.name == "sub").unwrap();
        assert!(sub.folder && !sub.link, "not in the mount table: part of the same filesystem");
    }

    #[test]
    fn a_snapshots_subvolume_is_not_entered_a_plain_snapshots_folder_is() {
        // snapper keeps its snapshots in /.snapshots, a subvolume of its own that is not mounted.
        let t = TempTree::new("linux-snapshots");
        t.file("data/.snapshots/1/snapshot/a.bin", 4_000);
        t.file("data/plain/.snapshots/b.bin", 4_000);
        let mounts = Mounts::of(Vec::new());
        let list = list_with(&t.0.join("data"), false, false, None, &mounts, &on_devices(&[std::path::Path::new("data/.snapshots")]));
        assert!(list.entries.iter().find(|e| e.name == ".snapshots").unwrap().link, "snapshots share their blocks with the files");
        let list = list_with(&t.0.join("data/plain"), false, false, None, &mounts, &on_devices(&[]));
        assert!(!list.entries.iter().find(|e| e.name == ".snapshots").unwrap().link, "a folder of that name on the same device is entered");
    }

    #[test]
    fn without_a_mount_table_a_folder_on_another_device_is_not_entered() {
        let t = TempTree::new("linux-no-table");
        t.file("data/sub/a.bin", 4_000);
        t.file("data/same/b.bin", 4_000);
        let other = [std::path::Path::new("data/sub")];
        let list = list_with(&t.0.join("data"), false, false, None, &Mounts::default(), &on_devices(&other));
        let by = |name: &str| list.entries.iter().find(|e| e.name == name).unwrap();
        assert!(by("sub").link, "the fallback compares device numbers");
        assert!(!by("same").link);
    }

    #[test]
    fn the_scan_of_a_mount_point_itself_is_listed() {
        let t = TempTree::new("linux-root-mount");
        t.file("a.bin", 4_000);
        let mounts = Mounts::of(vec![t.0.display().to_string()]);
        let list = list_with(&t.0, false, false, None, &mounts, &on_devices(&[]));
        assert_eq!(list.entries.len(), 1, "the scan's own root is the filesystem to measure");
    }

    #[test]
    fn a_bind_mount_of_the_same_device_is_not_entered_by_a_walk() {
        let t = TempTree::new("linux-bind");
        t.file("real/a.bin", 4_000);
        t.file("bound/b.bin", 4_000);
        let mounts = Mounts::of(vec![t.0.join("bound").display().to_string()]);
        let mut found = Vec::new();
        super::super::walk_with_mounts(mounts, &t.0, &mut |events| {
            found.extend(events.into_iter().filter_map(|e| if let Event::File(p, _) = e { Some(p.strip_prefix(&t.0).unwrap().to_path_buf()) } else { None }));
        });
        assert_eq!(found, [PathBuf::from("real/a.bin")]);
    }

    /// The files a walk of `root` finds with the mount table `table`, relative to `base`.
    fn files_with_table(table: &str, base: &std::path::Path, root: &std::path::Path) -> Vec<PathBuf> {
        let mounts = Mounts::of_table(crate::disks::mounts::mount_table_in(table));
        let mut found = Vec::new();
        super::super::walk_with_mounts(mounts, root, &mut |events| {
            found.extend(events.into_iter().filter_map(|e| if let Event::File(p, _) = e { Some(p.strip_prefix(base).unwrap().to_path_buf()) } else { None }));
        });
        found.sort();
        found
    }

    /// A btrfs layout as CachyOS, Arch, Fedora and openSUSE install it: `@` at `/`, `@home` and `@log`
    /// beside it, plus mounts that must stay out of a scan of `/`.
    fn subvolume_layout(t: &TempTree) -> String {
        for f in ["home/me/photo.jpg", "var/log/syslog", "usr/bin/tool", "proc/1/status", "mnt/usb/a.bin", "mnt/bind/x.bin", "mnt/home-again/me/photo.jpg", ".snapshots/1/snapshot/usr/bin/tool"] {
            t.file(f, 4_000);
        }
        let r = t.0.display();
        format!(
            "26 1 0:35 /@ {r} rw - btrfs /dev/nvme0n1p6 rw,subvol=/@\n\
             27 26 0:35 /@home {r}/home rw - btrfs /dev/nvme0n1p6 rw,subvol=/@home\n\
             28 26 0:35 /@log {r}/var/log rw - btrfs /dev/nvme0n1p6 rw,subvol=/@log\n\
             29 26 0:20 / {r}/proc rw - proc proc rw\n\
             30 26 8:1 / {r}/mnt/usb rw - ext4 /dev/sda1 rw\n\
             31 26 0:35 /@/usr/bin {r}/mnt/bind rw - btrfs /dev/nvme0n1p6 rw,subvol=/@\n\
             32 26 0:35 /@home {r}/mnt/home-again rw - btrfs /dev/nvme0n1p6 rw,subvol=/@home\n\
             33 26 0:35 /@snapshots {r}/.snapshots rw - btrfs /dev/nvme0n1p6 rw,subvol=/@snapshots\n"
        )
    }

    #[test]
    fn a_scan_of_the_root_enters_the_subvolumes_of_its_filesystem_mounted_beside_it() {
        let t = TempTree::new("linux-subvolumes");
        let table = subvolume_layout(&t);
        // In: what only those mounts show (@home, @log). Out: other filesystems, a bind mount of a folder already
        // walked, a second mount of @home, and the snapshots (they share their blocks with the files).
        assert_eq!(files_with_table(&table, &t.0, &t.0), [PathBuf::from("home/me/photo.jpg"), PathBuf::from("usr/bin/tool"), PathBuf::from("var/log/syslog")]);
    }

    #[test]
    fn a_scan_of_a_folder_enters_the_subvolumes_mounted_under_it_only() {
        let t = TempTree::new("linux-subvolumes-folder");
        let table = subvolume_layout(&t);
        assert_eq!(files_with_table(&table, &t.0, &t.0.join("var")), [PathBuf::from("var/log/syslog")]);
        assert_eq!(files_with_table(&table, &t.0, &t.0.join("home")), [PathBuf::from("home/me/photo.jpg")], "a scan of a mount point itself");
    }

    #[test]
    fn hard_links_on_different_devices_never_share_a_key() {
        // These two device numbers fold to the same 32 bits when xor-ed halves are used.
        let (a, b) = (0x0000_0001_0000_0001u64, 0u64);
        assert_ne!(hard_link_key(a, 7), hard_link_key(b, 7));
        assert_eq!(hard_link_key(a, 7), hard_link_key(a, 7), "the same file always has the same key");
        assert_ne!(hard_link_key(a, 7), hard_link_key(a, 8));
        assert_eq!(hard_link_key(a, 0), None, "no inode, no key");
    }

    #[test]
    fn hard_links_of_two_devices_with_the_same_inode_are_two_files() {
        use super::super::{Links, LINK_CAP};
        let links = Links::new(LINK_CAP);
        let mut events = Vec::new();
        let (a, b) = (hard_link_key(0x0000_0001_0000_0001, 7).unwrap(), hard_link_key(0, 7).unwrap());
        assert!(links.counts(a, &mut events) && links.counts(b, &mut events), "different files: both counted");
        assert!(!links.counts(a, &mut events), "the same file again: counted once");
    }

    #[test]
    #[ignore = "reads the real / and /proc of this machine"]
    fn a_scan_of_the_real_root_does_not_enter_the_pseudo_filesystems() {
        let list = super::list(std::path::Path::new("/"), true, false, &mut Vec::new(), None, false, &super::mounts());
        let proc = list.entries.iter().find(|e| e.name == "proc").expect("/proc exists");
        assert!(proc.link, "/proc is a mount of its own");
    }

    #[test]
    fn a_symbolic_link_is_not_followed() {
        let t = TempTree::new("linux-symlink");
        t.file("real/data.bin", 4_000);
        std::os::unix::fs::symlink(t.0.join("real"), t.0.join("alias")).unwrap();
        let (found, _) = scan(&t.0);
        assert_eq!(found.keys().cloned().collect::<Vec<_>>(), ["real/data.bin"]);
    }
}
