//! macOS: the free space of a volume (`statfs`) and a test file that
//! bypasses the file cache (`F_NOCACHE`), so both speeds are the drive's.

use std::path::Path;

/// The bytes free for this user on the volume of `folder`.
pub fn free_space(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `path` is NUL-terminated and `st` is a valid out-pointer.
    if unsafe { libc::statfs(path.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statfs filled `st` since it returned 0.
    let st = unsafe { st.assume_init() };
    Some(st.f_bavail * u64::from(st.f_bsize))
}

/// The test file is opened with the default options: the cache is turned
/// off on the open file by [`bypass_cache`].
pub fn direct_io(_o: &mut std::fs::OpenOptions) {}

/// Turns the file cache off for the open test file (`F_NOCACHE`).
pub fn bypass_cache(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd;
    // SAFETY: the descriptor belongs to `file`, open for this call.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub const NO_DEFAULT_FOLDER: &str = "benchmarks.errors.disk.noDefaultFolder.macos";

/// The temp folder.
pub fn default_folder() -> Option<std::path::PathBuf> {
    Some(std::env::temp_dir())
}

/// The volume does not allow turning its cache off: EINVAL or ENOTSUP.
pub fn refuses_direct_io(e: &std::io::Error) -> bool {
    e.raw_os_error().is_some_and(|code| code == libc::EINVAL || code == libc::ENOTSUP)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{left_in, run, scratch, small_job};
    use super::super::{DiskJob, DIRECT_IO_REFUSED};
    use super::*;

    #[test]
    fn free_space_of_an_existing_folder_is_read_and_a_missing_one_is_unknown() {
        let dir = scratch("free");
        assert!(free_space(&dir).is_some_and(|f| f > 0));
        assert_eq!(free_space(&dir.join("not-there")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_real_free_space_refuses_a_test_bigger_than_the_drive() {
        let dir = scratch("toobig");
        let free = free_space(&dir).expect("free space of the temp folder");
        let chunk = 1 << 20;
        let job = DiskJob { folder: dir.clone(), chunk, chunks: (free / chunk as u64 + 1) as usize, free: Box::new(super::super::free_space) };
        let s = run(job);
        assert_eq!(s.status().as_deref(), Some("Disk test failed: Not enough free space to run the test."));
        assert!(left_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_test_file_bypasses_the_cache() {
        let dir = scratch("nocache");
        let file = std::fs::File::create(dir.join("f")).unwrap();
        assert!(bypass_cache(&file).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_run_with_the_cache_bypassed_completes_and_deletes_the_file() {
        let dir = scratch("nocache-run");
        let s = run(small_job(&dir, None));
        assert_eq!(s.status().as_deref(), Some("Test complete"));
        assert!(left_in(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_cache_bypass_gives_the_direct_io_message() {
        for code in [libc::EINVAL, libc::ENOTSUP] {
            assert_eq!(super::super::open_failure(&std::io::Error::from_raw_os_error(code)), DIRECT_IO_REFUSED, "errno {code}");
        }
        assert!(!refuses_direct_io(&std::io::Error::from_raw_os_error(libc::ENOENT)));
    }
}
