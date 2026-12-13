//! The endpoint on Linux and macOS: a Unix socket in a folder only the
//! current user can open (mode 0700), the socket itself mode 0600.

use super::Link;
use std::io;
use std::net::Shutdown;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The socket's name inside its folder.
const SOCKET: &str = "mcp.sock";

/// Linux: the user's runtime folder (`$XDG_RUNTIME_DIR`, already the
/// user's alone and emptied at log out), else the app's data folder. macOS:
/// the app's data folder. Each in an `mcp` folder of its own.
pub fn address() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute()) {
        return Some(runtime.join(crate::settings::DATA_FOLDER).join(SOCKET));
    }
    crate::app_folders::data().map(|d| d.join("mcp").join(SOCKET))
}

pub fn connect(address: &Path) -> io::Result<Link> {
    link(UnixStream::connect(address)?)
}

fn link(stream: UnixStream) -> io::Result<Link> {
    let (reader, writer) = (stream.try_clone()?, stream.try_clone()?);
    Ok(Link {
        reader: Box::new(reader),
        writer: Box::new(writer),
        close: Arc::new(move || {
            let _ = stream.shutdown(Shutdown::Both);
        }),
    })
}

/// The listening socket and which file it is (device and inode), so that
/// stopping removes this socket and never another app's. A socket pair
/// wakes a waiting [`Server::accept`] without going through the file, which
/// may be gone by then.
pub struct Server {
    listener: UnixListener,
    path: PathBuf,
    file: (u64, u64),
    /// Written once by [`Server::wake`]; readable from then on.
    woken: UnixStream,
    wake: UnixStream,
}

impl Server {
    pub fn bind(path: &Path) -> io::Result<Server> {
        let folder = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the socket needs a folder"))?;
        private_folder(folder)?;
        let listener = match UnixListener::bind(path) {
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                if UnixStream::connect(path).is_ok() {
                    return Err(io::Error::new(io::ErrorKind::AddrInUse, "another Ultimate PC Manager already answers AI clients"));
                }
                // Left by an app that did not stop: nothing answers on it.
                std::fs::remove_file(path)?;
                UnixListener::bind(path)?
            }
            bound => bound?,
        };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        let meta = std::fs::symlink_metadata(path)?;
        // Not blocking: a client that leaves between the wait and the
        // accept must not hold the accept.
        listener.set_nonblocking(true)?;
        let (woken, wake) = UnixStream::pair()?;
        Ok(Server { listener, path: path.to_path_buf(), file: (meta.dev(), meta.ino()), woken, wake })
    }

    /// Waits for the next client; fails at once, now and later, once woken.
    pub fn accept(&self) -> io::Result<Link> {
        loop {
            let mut fds = [
                libc::pollfd { fd: self.listener.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: self.woken.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            // SAFETY: `fds` holds two pollfds for open descriptors and
            // lives across the call.
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) } < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if fds[1].revents != 0 {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "the endpoint is stopping"));
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    // On macOS the stream takes the listener's mode.
                    stream.set_nonblocking(false)?;
                    return link(stream);
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Ends a wait in [`Server::accept`], and every later one.
    pub fn wake(&self) {
        let _ = (&self.wake).write(&[1]);
    }

    /// Removes the socket file if it is still this one.
    pub fn remove(&self) {
        if std::fs::symlink_metadata(&self.path).is_ok_and(|m| (m.dev(), m.ino()) == self.file) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Creates `folder` if needed and makes it the current user's alone; a
/// folder another user owns is refused.
fn private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let meta = std::fs::symlink_metadata(folder)?;
    // SAFETY: getuid has no preconditions and cannot fail.
    let me = unsafe { libc::getuid() };
    if !meta.is_dir() || meta.uid() != me {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not this user's folder", folder.display())));
    }
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))
}

/// A socket path in a new scratch folder (short: sockets' paths are
/// limited to about 100 bytes).
#[cfg(test)]
pub fn test_address() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("upm-mcp-{}-{n}", std::process::id())).join(SOCKET)
}

#[cfg(test)]
pub fn forget_test_address(path: &Path) {
    if let Some(folder) = path.parent() {
        let _ = std::fs::remove_dir_all(folder);
    }
}
