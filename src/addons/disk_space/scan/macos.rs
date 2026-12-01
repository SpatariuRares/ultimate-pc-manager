//! macOS: the shared Unix listing (see `unix.rs`) with the mount table of
//! this Mac. The startup disk is two volumes: the read-only system volume
//! at / and the data volume, mounted again at /System/Volumes/Data and
//! reached from / through firmlinks (/Users, /Applications, ...). The
//! walk enters a firmlink (a folder, not a mount point) and leaves the
//! data volume's mount point alone, so each file is counted once; other
//! volumes (/Volumes/..., /dev, the Preboot and VM volumes) are not entered.

use super::Mounts;
pub use super::unix::list;

/// The mount points of this Mac, read from the kernel's mount table
/// (`getfsstat`); unknown when it cannot be read.
pub fn mounts() -> Mounts {
    match mount_points() {
        Some(points) => Mounts::of(points),
        None => Mounts::default(),
    }
}

/// Where every mounted filesystem is mounted, or None when the table
/// cannot be read.
fn mount_points() -> Option<Vec<String>> {
    // SAFETY: a null buffer asks only for the count; the second call writes
    // at most `capacity` records into a buffer of that many, and only the
    // records it says it wrote are read.
    unsafe {
        let count = libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT);
        if count < 0 {
            return None;
        }
        // Room for a few mounts made between the two calls.
        let capacity = count as usize + 8;
        let mut table: Vec<libc::statfs> = vec![std::mem::zeroed(); capacity];
        let bytes = (capacity * std::mem::size_of::<libc::statfs>()) as libc::c_int;
        let written = libc::getfsstat(table.as_mut_ptr(), bytes, libc::MNT_NOWAIT);
        if written < 0 {
            return None;
        }
        table.truncate(written as usize);
        Some(table.iter().map(|fs| std::ffi::CStr::from_ptr(fs.f_mntonname.as_ptr()).to_string_lossy().into_owned()).collect())
    }
}

/// `QOS_CLASS_UTILITY` from `<sys/qos.h>`.
const QOS_CLASS_UTILITY: u32 = 0x11;

extern "C" {
    /// From `<pthread/qos.h>` (not exported by the libc crate).
    fn pthread_set_qos_class_self_np(class: u32, relative_priority: libc::c_int) -> libc::c_int;
}

/// Moves the calling thread to the utility quality of service for the rest
/// of its life: below the app's own work in CPU and disk priority, so the
/// Mac stays responsive while a scan runs. The background class
/// (`QOS_CLASS_BACKGROUND`, `PRIO_DARWIN_BG`) is not used: it throttles the
/// disk reads behind any other disk work, and a scan then crawls whenever
/// the Mac is busy (the reason Windows dropped its background mode too).
pub fn lower_priority() {
    // SAFETY: changes only the calling thread's own quality of service.
    unsafe {
        pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::TempTree;
    use super::super::{walk_with_mounts, Event, Mounts};
    use std::path::PathBuf;

    /// The files a walk of `root` finds, relative to it, sorted.
    fn files(mounts: Mounts, root: &std::path::Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        walk_with_mounts(mounts, root, &mut |events| {
            found.extend(events.into_iter().filter_map(|e| if let Event::File(p, _) = e { Some(p.strip_prefix(root).unwrap().to_path_buf()) } else { None }));
        });
        found.sort();
        found
    }

    #[test]
    fn a_scan_of_the_startup_disk_counts_firmlinked_folders_once() {
        // The startup disk's layout: /Users is a firmlink into the data
        // volume, which is mounted again at /System/Volumes/Data, and an
        // external disk sits under /Volumes.
        let t = TempTree::new("macos-firmlinks");
        t.file("Users/me/photo.jpg", 4_000);
        t.file("System/Volumes/Data/Users/me/photo.jpg", 4_000);
        t.file("System/Library/kernel", 4_000);
        t.file("Volumes/Backup/old.zip", 4_000);
        let at = |rel: &str| t.0.join(rel).display().to_string();
        let mounts = Mounts::of(vec![t.0.display().to_string(), at("System/Volumes/Data"), at("Volumes/Backup")]);
        assert_eq!(files(mounts, &t.0), [PathBuf::from("System/Library/kernel"), PathBuf::from("Users/me/photo.jpg")]);
    }

    #[test]
    fn a_hard_linked_file_is_counted_once() {
        let t = TempTree::new("macos-links");
        t.file("a/data.bin", 20_000);
        t.hard_link("b/again.bin", "a/data.bin");
        t.file("c/other.bin", 5_000);
        let found = files(Mounts::of(Vec::new()), &t.0);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.contains(&PathBuf::from("c/other.bin")));
    }

    #[test]
    fn the_scanning_thread_runs_at_a_lower_priority() {
        extern "C" {
            fn pthread_get_qos_class_np(thread: libc::pthread_t, class: *mut u32, relative_priority: *mut libc::c_int) -> libc::c_int;
        }
        let class = std::thread::spawn(|| {
            super::lower_priority();
            let (mut class, mut relative) = (0u32, 0);
            // SAFETY: reads the calling thread's own quality of service into two locals.
            unsafe { pthread_get_qos_class_np(libc::pthread_self(), &mut class, &mut relative) };
            class
        });
        assert_eq!(class.join().unwrap(), 0x11, "QOS_CLASS_UTILITY");
    }

    #[test]
    fn real_mac_the_data_volume_is_not_entered_but_its_firmlinks_are() {
        let mounts = super::mounts();
        let volumes = super::list(std::path::Path::new("/System/Volumes"), true, false, &mut Vec::new(), None, false, &mounts);
        let data = volumes.entries.iter().find(|e| e.name == "Data").expect("/System/Volumes/Data exists");
        assert!(data.folder && data.link, "the data volume's mount point is left alone");
        let root = super::list(std::path::Path::new("/"), true, false, &mut Vec::new(), None, false, &mounts);
        let users = root.entries.iter().find(|e| e.name == "Users").expect("/Users exists");
        assert!(users.folder && !users.link, "the /Users firmlink is entered");
    }
}
