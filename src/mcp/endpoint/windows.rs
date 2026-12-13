//! The endpoint on Windows: a local named pipe whose only access is the
//! current user's (an explicit DACL, the user as owner), that refuses
//! remote clients and is created as the first instance of its name, so
//! another user cannot open it nor serve it in its place.

use super::Link;
use crate::win_ffi::{from_wide, wide_path, Handle};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::{
    GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ,
    GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, WaitNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForMultipleObjects, INFINITE};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// `\\.\pipe\UltimatePCManager-mcp-<the user's SID>`: one pipe per user.
pub fn address() -> Option<PathBuf> {
    let sid = current_user_sid().ok()?;
    Some(PathBuf::from(format!(r"\\.\pipe\{}-mcp-{sid}", crate::settings::DATA_FOLDER)))
}

pub fn connect(address: &Path) -> io::Result<Link> {
    let name = wide_path(address);
    let open = || {
        // SAFETY: `name` is NUL-terminated; the other arguments are plain
        // values. The server cannot impersonate this client beyond
        // identification.
        unsafe {
            CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut())
        }
    };
    let mut handle = open();
    // SAFETY: GetLastError has no preconditions.
    if handle == INVALID_HANDLE_VALUE && unsafe { GetLastError() } == ERROR_PIPE_BUSY {
        // SAFETY: `name` is NUL-terminated.
        unsafe { WaitNamedPipeW(name.as_ptr(), 2000) };
        handle = open();
    }
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let pipe = Arc::new(Pipe::new(handle)?);
    // Served by this user's app, not a pipe another user made first.
    if owner_sid(handle)? != current_user_sid()? {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the pipe is not this user's"));
    }
    Ok(link(pipe))
}

fn link(pipe: Arc<Pipe>) -> Link {
    let close = pipe.clone();
    Link { reader: Box::new(PipeEnd(pipe.clone())), writer: Box::new(PipeEnd(pipe)), close: Arc::new(move || close.cancel()) }
}

/// The pipe's instances: the one waiting for the next client.
pub struct Server {
    name: Vec<u16>,
    descriptor: Descriptor,
    waiting: Mutex<Option<Arc<Pipe>>>,
    /// Set once by [`Server::wake`]: every wait in [`Server::accept`], now
    /// or later, ends. The server's own, so that waking never cancels an
    /// instance just handed to a client while the next one stays waiting.
    stopping: Event,
}

impl Server {
    pub fn bind(address: &Path) -> io::Result<Server> {
        let descriptor = Descriptor::for_current_user()?;
        let name = wide_path(address);
        let first = instance(&name, &descriptor, true)?;
        Ok(Server { name, descriptor, waiting: Mutex::new(Some(Arc::new(first))), stopping: Event::new()? })
    }

    /// Waits for the next client; fails at once, now and later, once woken.
    pub fn accept(&self) -> io::Result<Link> {
        let pipe = self.waiting.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or_else(|| io::Error::from(io::ErrorKind::NotConnected))?;
        // SAFETY: the handle is the pipe's, `ov` is the operation's own.
        pipe.run_until(|ov| unsafe { ConnectNamedPipe(pipe.handle, ov) }, ERROR_PIPE_CONNECTED, Some(&self.stopping))?;
        // The next client finds an instance waiting.
        let next = instance(&self.name, &self.descriptor, false)?;
        *self.waiting.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(next));
        Ok(link(pipe))
    }

    /// Ends a wait in [`Server::accept`], and every later one.
    pub fn wake(&self) {
        self.stopping.set();
    }

    /// Closes the waiting instance: with the connections closed, the pipe
    /// is gone.
    pub fn remove(&self) {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

/// A new instance of the pipe, the first one refused if the name exists.
fn instance(name: &[u16], descriptor: &Descriptor, first: bool) -> io::Result<Pipe> {
    let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descriptor.0, bInheritHandle: 0 };
    let open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    // SAFETY: `name` is NUL-terminated and `attributes` lives across the call.
    let handle = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Pipe::new(handle)
}

/// A security descriptor (owner and DACL: the current user alone), freed
/// when dropped.
struct Descriptor(PSECURITY_DESCRIPTOR);

// SAFETY: the descriptor is only read once made, never changed.
unsafe impl Send for Descriptor {}
// SAFETY: as above.
unsafe impl Sync for Descriptor {}

impl Descriptor {
    fn for_current_user() -> io::Result<Descriptor> {
        let sid = current_user_sid()?;
        let sddl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})").encode_utf16().chain(Some(0)).collect();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: `sddl` is NUL-terminated; on success the descriptor is
        // ours to free with LocalFree.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), SDDL_REVISION_1, &mut descriptor, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Descriptor(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: made by ConvertStringSecurityDescriptorToSecurityDescriptorW.
        unsafe { LocalFree(self.0) };
    }
}

/// The current user's SID as text ("S-1-5-21-...").
fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: the current process's pseudo handle needs no closing; the
    // token, when opened, is owned by `Handle`.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Handle(token);
    let mut size = 0u32;
    // SAFETY: a size query (no buffer).
    unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut size) };
    // u64s keep TOKEN_USER aligned.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds `size` bytes.
    if unsafe { GetTokenInformation(token.0, TokenUser, buffer.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: filled by GetTokenInformation as a TOKEN_USER, whose SID
    // points inside `buffer`, alive while it is read.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    sid_text(sid)
}

/// The SID of the owner of the kernel object `handle` as text.
fn owner_sid(handle: HANDLE) -> io::Result<String> {
    let mut owner = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `handle` is open with READ_CONTROL (in GENERIC_READ); the
    // descriptor, which `owner` points into, is freed after reading it.
    let status = unsafe { GetSecurityInfo(handle, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, &mut owner, null_mut(), null_mut(), null_mut(), &mut descriptor) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let text = sid_text(owner);
    // SAFETY: allocated by GetSecurityInfo.
    unsafe { LocalFree(descriptor) };
    text
}

fn sid_text(sid: windows_sys::Win32::Security::PSID) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: `sid` is a valid SID; the text is freed with LocalFree.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a NUL-terminated string from ConvertSidToStringSidW.
    let s = unsafe { from_wide(text) };
    // SAFETY: allocated by ConvertSidToStringSidW.
    unsafe { LocalFree(text.cast()) };
    Ok(s)
}

/// A manual-reset event, never reset once set, closed when dropped.
struct Event(Handle);

// SAFETY: events may be set and waited on from any thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    fn new() -> io::Result<Event> {
        // SAFETY: a manual-reset event, initially not set.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Event(Handle(event)))
    }

    fn set(&self) {
        // SAFETY: the event is open while `self` lives.
        unsafe { SetEvent(self.0 .0) };
    }
}

/// An overlapped pipe handle that two threads read and write at once, and
/// any thread cancels for good (its reads then end as at end of input).
struct Pipe {
    handle: HANDLE,
    /// Set once by [`Pipe::cancel`], never reset.
    cancelled: HANDLE,
}

// SAFETY: overlapped handles may be used from several threads at once;
// each operation has its own OVERLAPPED and event.
unsafe impl Send for Pipe {}
// SAFETY: as above.
unsafe impl Sync for Pipe {}

impl Pipe {
    fn new(handle: HANDLE) -> io::Result<Pipe> {
        // SAFETY: a manual-reset event, initially not set.
        let cancelled = unsafe { CreateEventW(null(), 1, 0, null()) };
        if cancelled.is_null() {
            let e = io::Error::last_os_error();
            drop(Handle(handle));
            return Err(e);
        }
        Ok(Pipe { handle, cancelled })
    }

    fn cancel(&self) {
        // SAFETY: the event lives as long as the pipe.
        unsafe { SetEvent(self.cancelled) };
    }

    /// Runs one overlapped operation to its end or until cancelled; `done`
    /// is an error code that means it already succeeded.
    fn run(&self, start: impl FnOnce(*mut OVERLAPPED) -> i32, done: u32) -> io::Result<u32> {
        self.run_until(start, done, None)
    }

    /// As [`Pipe::run`], also ended once `stop` is set.
    fn run_until(&self, start: impl FnOnce(*mut OVERLAPPED) -> i32, done: u32, stop: Option<&Event>) -> io::Result<u32> {
        // SAFETY: a manual-reset event for this operation alone.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        let event = Handle(event);
        // SAFETY: OVERLAPPED is plain data; zero is its initial state.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = event.0;
        if start(&mut ov) == 0 {
            // SAFETY: GetLastError has no preconditions.
            match unsafe { GetLastError() } {
                e if e == done => return Ok(0),
                ERROR_IO_PENDING => {
                    let mut events = vec![event.0, self.cancelled];
                    events.extend(stop.map(|s| s.0 .0));
                    // SAFETY: every event is open for the wait.
                    if unsafe { WaitForMultipleObjects(events.len() as u32, events.as_ptr(), 0, INFINITE) } != WAIT_OBJECT_0 {
                        // SAFETY: cancels this operation, still pending on `ov`.
                        unsafe { CancelIoEx(self.handle, &ov) };
                    }
                }
                e => return Err(io::Error::from_raw_os_error(e as i32)),
            }
        }
        let mut n = 0u32;
        // SAFETY: waits for the operation on `ov` to end before `ov` goes.
        if unsafe { GetOverlappedResult(self.handle, &ov, &mut n, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(n)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        drop(Handle(self.handle));
        drop(Handle(self.cancelled));
    }
}

/// One direction of a [`Pipe`].
struct PipeEnd(Arc<Pipe>);

impl Read for PipeEnd {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        let pipe = &self.0;
        // SAFETY: `buf` holds `len` bytes and outlives the operation.
        match pipe.run(|ov| unsafe { ReadFile(pipe.handle, buf.as_mut_ptr(), len, null_mut(), ov) }, u32::MAX) {
            Ok(n) => Ok(n as usize),
            Err(e) if [ERROR_BROKEN_PIPE, ERROR_OPERATION_ABORTED, ERROR_PIPE_NOT_CONNECTED].map(|c| c as i32).contains(&e.raw_os_error().unwrap_or(0)) => Ok(0),
            Err(e) => Err(e),
        }
    }
}

impl Write for PipeEnd {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let len = buf.len().min(u32::MAX as usize) as u32;
        let pipe = &self.0;
        // SAFETY: `buf` holds `len` bytes and outlives the operation.
        match pipe.run(|ov| unsafe { WriteFile(pipe.handle, buf.as_ptr(), len, null_mut(), ov) }, u32::MAX)? {
            0 if !buf.is_empty() => Err(io::Error::from(io::ErrorKind::BrokenPipe)),
            n => Ok(n as usize),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// A pipe name of its own for one test.
#[cfg(test)]
pub fn test_address() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    PathBuf::from(format!(r"\\.\pipe\upm-mcp-test-{}-{n}", std::process::id()))
}

/// A pipe leaves nothing behind.
#[cfg(test)]
pub fn forget_test_address(_: &Path) {}
