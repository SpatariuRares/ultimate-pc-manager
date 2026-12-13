//! Windows: NtQuerySystemInformation and the process's PEB, window walk,
//! handle list and priority class.

use crate::availability::SystemFacility;

/// The system facilities this reader implements here: the handle counts, the
/// architecture, and the open handles and registry keys a process holds.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::ProcessHandleCounts, SystemFacility::ProcessArchitecture, SystemFacility::OpenHandles, SystemFacility::ProcessRegistryKeys];

use super::Counts;
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::*;
use windows_sys::Win32::System::Threading::{GetProcessGroupAffinity, IsWow64Process2, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

mod resources;

pub use resources::{command_line_and_environment, open_resources};

/// SystemProcessInformation, for NtQuerySystemInformation.
const SYSTEM_PROCESS_INFORMATION: u32 = 5;
/// STATUS_INFO_LENGTH_MISMATCH: the buffer was too small.
const LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

/// SYSTEM_PROCESS_INFORMATION as ntdll lays it out, up to the I/O
/// counters (the `Thread` array follows). Offsets on x64 / x86 are given
/// per field and checked at compile time below; repr(C) gives the same
/// padding as the C struct on both.
#[repr(C)]
#[allow(dead_code)]
struct Entry {
    next: u32,                  // 0x00 / 0x00
    threads: u32,               // 0x04 / 0x04
    working_set_private: i64,   // 0x08 / 0x08
    hard_faults: u32,           // 0x10 / 0x10
    threads_high: u32,          // 0x14 / 0x14
    cycle_time: u64,            // 0x18 / 0x18
    create_time: i64,           // 0x20 / 0x20
    user_time: i64,             // 0x28 / 0x28
    kernel_time: i64,           // 0x30 / 0x30
    image_len: u16,             // 0x38 / 0x38 (UNICODE_STRING ImageName)
    image_max: u16,             // 0x3a / 0x3a
    image: *const u16,          // 0x40 / 0x3c
    base_priority: i32,         // 0x48 / 0x40
    pid: usize,                 // 0x50 / 0x44
    parent: usize,              // 0x58 / 0x48
    handles: u32,               // 0x60 / 0x4c
    session: u32,               // 0x64 / 0x50
    key: usize,                 // 0x68 / 0x54
    peak_virtual: usize,        // 0x70 / 0x58
    virtual_size: usize,        // 0x78 / 0x5c
    page_faults: u32,           // 0x80 / 0x60
    peak_working_set: usize,    // 0x88 / 0x64
    working_set: usize,         // 0x90 / 0x68
    quota_peak_paged: usize,    // 0x98 / 0x6c
    quota_paged: usize,         // 0xa0 / 0x70
    quota_peak_nonpaged: usize, // 0xa8 / 0x74
    quota_nonpaged: usize,      // 0xb0 / 0x78
    pagefile: usize,            // 0xb8 / 0x7c (PagefileUsage: the commit size)
    peak_pagefile: usize,       // 0xc0 / 0x80
    private_pages: usize,       // 0xc8 / 0x84
    read_ops: i64,              // 0xd0 / 0x88 (ReadOperationCount)
    write_ops: i64,             // 0xd8 / 0x90
    other_ops: i64,             // 0xe0 / 0x98
    read_bytes: i64,            // 0xe8 / 0xa0 (ReadTransferCount)
    write_bytes: i64,           // 0xf0 / 0xa8
    other_bytes: i64,           // 0xf8 / 0xb0
}

/// Checks every field's offset, and the size, against the layout above:
/// (x64, x86) for each.
macro_rules! layout {
    ($($field:ident: $x64:literal, $x86:literal;)* => size $s64:literal, $s86:literal) => {
        #[cfg(target_pointer_width = "64")]
        const _: () = {
            $(assert!(std::mem::offset_of!(Entry, $field) == $x64);)*
            assert!(std::mem::size_of::<Entry>() == $s64);
        };
        #[cfg(target_pointer_width = "32")]
        const _: () = {
            $(assert!(std::mem::offset_of!(Entry, $field) == $x86);)*
            assert!(std::mem::size_of::<Entry>() == $s86);
        };
    };
}
layout! {
    next: 0x00, 0x00; threads: 0x04, 0x04; working_set_private: 0x08, 0x08; hard_faults: 0x10, 0x10;
    threads_high: 0x14, 0x14; cycle_time: 0x18, 0x18; create_time: 0x20, 0x20; user_time: 0x28, 0x28;
    kernel_time: 0x30, 0x30; image_len: 0x38, 0x38; image_max: 0x3a, 0x3a; image: 0x40, 0x3c;
    base_priority: 0x48, 0x40; pid: 0x50, 0x44; parent: 0x58, 0x48; handles: 0x60, 0x4c;
    session: 0x64, 0x50; key: 0x68, 0x54; peak_virtual: 0x70, 0x58; virtual_size: 0x78, 0x5c;
    page_faults: 0x80, 0x60; peak_working_set: 0x88, 0x64; working_set: 0x90, 0x68;
    quota_peak_paged: 0x98, 0x6c; quota_paged: 0xa0, 0x70; quota_peak_nonpaged: 0xa8, 0x74;
    quota_nonpaged: 0xb0, 0x78; pagefile: 0xb8, 0x7c; peak_pagefile: 0xc0, 0x80; private_pages: 0xc8, 0x84;
    read_ops: 0xd0, 0x88; write_ops: 0xd8, 0x90; other_ops: 0xe0, 0x98; read_bytes: 0xe8, 0xa0;
    write_bytes: 0xf0, 0xa8; other_bytes: 0xf8, 0xb0;
    => size 0x100, 0xb8
}

/// SYSTEM_THREAD_INFORMATION, `Entry::threads` of them right after each
/// entry; offsets on x64 / x86 checked at compile time below.
#[repr(C)]
#[allow(dead_code)]
struct Thread {
    kernel_time: i64,      // 0x00 / 0x00
    user_time: i64,        // 0x08 / 0x08
    create_time: i64,      // 0x10 / 0x10
    wait_time: u32,        // 0x18 / 0x18
    start: usize,          // 0x20 / 0x1c
    process: usize,        // 0x28 / 0x20 (CLIENT_ID)
    thread: usize,         // 0x30 / 0x24
    priority: i32,         // 0x38 / 0x28
    base_priority: i32,    // 0x3c / 0x2c
    context_switches: u32, // 0x40 / 0x30
    state: u32,            // 0x44 / 0x34 (KTHREAD_STATE)
    wait_reason: u32,      // 0x48 / 0x38 (KWAIT_REASON)
}
const _: () = {
    #[cfg(target_pointer_width = "64")]
    let at = [0x00, 0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x38, 0x3c, 0x40, 0x44, 0x48, 0x50];
    #[cfg(target_pointer_width = "32")]
    let at = [0x00, 0x08, 0x10, 0x18, 0x1c, 0x20, 0x24, 0x28, 0x2c, 0x30, 0x34, 0x38, 0x40];
    use std::mem::offset_of;
    assert!(offset_of!(Thread, kernel_time) == at[0] && offset_of!(Thread, user_time) == at[1]);
    assert!(offset_of!(Thread, create_time) == at[2] && offset_of!(Thread, wait_time) == at[3]);
    assert!(offset_of!(Thread, start) == at[4] && offset_of!(Thread, process) == at[5]);
    assert!(offset_of!(Thread, thread) == at[6] && offset_of!(Thread, priority) == at[7]);
    assert!(offset_of!(Thread, base_priority) == at[8] && offset_of!(Thread, context_switches) == at[9]);
    assert!(offset_of!(Thread, state) == at[10] && offset_of!(Thread, wait_reason) == at[11]);
    assert!(std::mem::size_of::<Thread>() == at[12]);
};
/// KTHREAD_STATE Waiting and KWAIT_REASON Suspended: a suspended thread.
const WAITING: u32 = 5;
const SUSPENDED: u32 = 5;

type Query = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

fn query() -> Option<Query> {
    static QUERY: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let f = QUERY.get_or_init(|| {
        let lib = crate::win_ffi::wide("ntdll.dll");
        // SAFETY: `lib` is a NUL-terminated name; ntdll is loaded in every
        // process, so the module stays valid for the program's life.
        unsafe {
            let h = LoadLibraryW(lib.as_ptr());
            if h.is_null() {
                return None;
            }
            GetProcAddress(h, c"NtQuerySystemInformation".as_ptr().cast()).map(|f| f as usize)
        }
    });
    // SAFETY: the address is ntdll's NtQuerySystemInformation, whose
    // signature is `Query`.
    f.map(|f| unsafe { std::mem::transmute::<usize, Query>(f) })
}

/// Fills `buf` with the system's process list (SystemProcessInformation),
/// growing it as needed; false when Windows did not give it.
fn read_all(buf: &mut Vec<u64>) -> bool {
    let Some(query) = query() else { return false };
    if buf.is_empty() {
        *buf = vec![0; 256 * 1024 / 8];
    }
    let mut len = 0u32;
    loop {
        let bytes = (buf.len() * 8) as u32;
        // SAFETY: the buffer is writable for `bytes` bytes and `len` is a
        // valid out-param.
        let status = unsafe { query(SYSTEM_PROCESS_INFORMATION, buf.as_mut_ptr() as *mut c_void, bytes, &mut len) };
        if status == LENGTH_MISMATCH && buf.len() < 64 * 1024 * 1024 / 8 {
            *buf = vec![0; (len as usize).max(bytes as usize * 2).div_ceil(8) + 8192];
            continue;
        }
        return status >= 0;
    }
}

/// The Memory column keeps sysinfo's working set.
pub fn memory(_pid: u32) -> Option<u64> {
    None
}

/// The IDs of the threads of `pid`, from the thread array that follows
/// its entry in one NtQuerySystemInformation call; `None` when the
/// process is not listed.
pub fn thread_ids(pid: u32) -> Option<Vec<u32>> {
    let mut buf = Vec::new();
    if !read_all(&mut buf) {
        return None;
    }
    let total = buf.len() * 8;
    let base = buf.as_ptr() as *const u8;
    let mut at = 0usize;
    while at + std::mem::size_of::<Entry>() <= total {
        // SAFETY: the whole entry lies inside the buffer (checked by the
        // loop condition) and read_unaligned needs no alignment.
        let e = unsafe { std::ptr::read_unaligned(base.add(at) as *const Entry) };
        if e.pid as u32 == pid {
            let first = at + std::mem::size_of::<Entry>();
            let end = first + e.threads as usize * std::mem::size_of::<Thread>();
            if end > total || (e.next != 0 && end > at + e.next as usize) {
                return None;
            }
            let ids = (0..e.threads as usize)
                .map(|i| {
                    // SAFETY: thread `i` lies inside the buffer (checked
                    // above) and read_unaligned needs no alignment.
                    let t = unsafe { std::ptr::read_unaligned(base.add(first + i * std::mem::size_of::<Thread>()) as *const Thread) };
                    t.thread as u32
                })
                .collect();
            return Some(ids);
        }
        if e.next == 0 {
            break;
        }
        at += e.next as usize;
    }
    None
}

/// Every process's counts by PID, from one NtQuerySystemInformation call.
pub fn counts(buf: &mut Vec<u64>) -> HashMap<u32, Counts> {
    let mut out = HashMap::new();
    if !read_all(buf) {
        return out;
    }
    let total = buf.len() * 8;
    let base = buf.as_ptr() as *const u8;
    let mut at = 0usize;
    while at + std::mem::size_of::<Entry>() <= total {
        // SAFETY: the whole entry lies inside the buffer (checked by the
        // loop condition) and read_unaligned needs no alignment.
        let e = unsafe { std::ptr::read_unaligned(base.add(at) as *const Entry) };
        // Times are in 100 ns units.
        let time = |t: i64| Duration::from_nanos((t.max(0) as u64).saturating_mul(100));
        let ticks = (e.user_time.max(0) + e.kernel_time.max(0)) as u64;
        // The thread array, when it lies inside the entry and the buffer.
        let first = at + std::mem::size_of::<Entry>();
        let end = first + e.threads as usize * std::mem::size_of::<Thread>();
        let fits = end <= total && (e.next == 0 || end <= at + e.next as usize);
        let suspended = fits
            && e.threads > 0
            && (0..e.threads as usize).all(|i| {
                // SAFETY: thread `i` lies inside the buffer (`fits`) and
                // read_unaligned needs no alignment.
                let t = unsafe { std::ptr::read_unaligned(base.add(first + i * std::mem::size_of::<Thread>()) as *const Thread) };
                t.state == WAITING && t.wait_reason == SUSPENDED
            });
        out.insert(
            e.pid as u32,
            Counts {
                threads: e.threads,
                handles: e.handles,
                peak_mem: e.peak_working_set as u64,
                page_faults: e.page_faults,
                cpu_time: Duration::from_nanos(ticks.saturating_mul(100)),
                kernel_time: time(e.kernel_time),
                user_time: time(e.user_time),
                session: e.session,
                working_set: e.working_set as u64,
                commit: e.pagefile as u64,
                private_ws: e.working_set_private.max(0) as u64,
                io_read: e.read_bytes.max(0) as u64,
                io_write: e.write_bytes.max(0) as u64,
                io_other: e.other_bytes.max(0) as u64,
                io_read_ops: e.read_ops.max(0) as u64,
                io_write_ops: e.write_ops.max(0) as u64,
                base_priority: e.base_priority,
                created: e.create_time,
                suspended,
            },
        );
        if e.next == 0 {
            break;
        }
        at += e.next as usize;
    }
    out
}

/// The architecture the process runs as ("x64", "x86", "ARM64" or "ARM",
/// empty when unknown) and its processor group (0 when unknown), from
/// one open of the process.
pub fn identity(pid: u32) -> (&'static str, u16) {
    // SAFETY: the handle is checked before use and closed by `Handle`;
    // the machines, the count and the group array are out-params of the
    // right type, the array as long as the count says.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return ("", 0);
        }
        let h = crate::win_ffi::Handle(h);
        let (mut process, mut native) = (0u16, 0u16);
        let arch = if IsWow64Process2(h.0, &mut process, &mut native) == 0 {
            ""
        } else {
            // Not under WOW64: the process runs as the machine does.
            let machine = if process == IMAGE_FILE_MACHINE_UNKNOWN { native } else { process };
            match machine {
                IMAGE_FILE_MACHINE_AMD64 => "x64",
                IMAGE_FILE_MACHINE_I386 => "x86",
                IMAGE_FILE_MACHINE_ARM64 => "ARM64",
                IMAGE_FILE_MACHINE_ARMNT | IMAGE_FILE_MACHINE_ARM => "ARM",
                _ => "",
            }
        };
        // The first of the process's groups (a process starts in one).
        let (mut count, mut groups) = (4u16, [0u16; 4]);
        let group = if GetProcessGroupAffinity(h.0, &mut count, groups.as_mut_ptr()) != 0 && count > 0 { groups[0] } else { 0 };
        (arch, group)
    }
}

/// The priority class from GetPriorityClass; `None` when the process
/// cannot be opened.
pub fn priority_class(pid: u32) -> Option<&'static str> {
    crate::process_actions::get_priority(pid)
}

/// The PIDs that own a visible, titled top-level window that is not a
/// tool window or owned by another window: the processes listed as
/// Apps; and those of them with such a window that hangs
/// (IsHungAppWindow: Not responding). One EnumWindows walk per sample.
/// The PID that owns `hwnd` when it is a window of the kind that lists
/// its process under Apps: visible, titled, not a tool window and not
/// owned by another window.
///
/// # Safety
/// `hwnd` is a window handle Windows gave (it may have closed since).
unsafe fn app_window_pid(hwnd: windows_sys::Win32::Foundation::HWND) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: each call takes any window handle and fails cleanly for
    // one that has closed.
    unsafe {
        let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
        if IsWindowVisible(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() || tool || GetWindowTextLengthW(hwnd) == 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (pid != 0).then_some(pid)
    }
}

/// The PID that owns `hwnd` when it is visible (any kind of top-level
/// window).
///
/// # Safety
/// `hwnd` is a window handle Windows gave (it may have closed since).
unsafe fn visible_window_pid(hwnd: windows_sys::Win32::Foundation::HWND) -> Option<u32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    // SAFETY: both calls take any window handle and fail cleanly for
    // one that has closed.
    unsafe {
        if IsWindowVisible(hwnd) == 0 {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (pid != 0).then_some(pid)
    }
}

/// The working folder of the process: this system does not tell it.
pub fn working_folder(_pid: u32) -> Option<String> {
    None
}

/// Brings up the first window of `pid` that [`app_window_pid`] counts,
/// else its first visible one (restored when minimized); false when it
/// has none or Windows refuses.
pub fn bring_to_front(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    /// The PID looked for, then its first App window and its first
    /// visible window.
    struct Look(u32, HWND, HWND);
    unsafe extern "system" fn each(hwnd: HWND, look: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `look` is the value passed to EnumWindows below,
        // alive for the whole walk; `hwnd` is a window EnumWindows gives.
        unsafe {
            let look = &mut *(look as *mut Look);
            if app_window_pid(hwnd) == Some(look.0) {
                look.1 = hwnd;
                return 0;
            }
            if look.2.is_null() && visible_window_pid(hwnd) == Some(look.0) {
                look.2 = hwnd;
            }
        }
        1
    }
    let mut look = Look(pid, std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the callback only touches `look`, which outlives the
    // call; the window found is checked before use.
    unsafe {
        EnumWindows(Some(each), &mut look as *mut _ as LPARAM);
        let hwnd = if look.1.is_null() { look.2 } else { look.1 };
        if hwnd.is_null() {
            return false;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd) != 0
    }
}

pub fn windows() -> super::Windows {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn each(hwnd: HWND, pids: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `pids` is the set passed to EnumWindows below, alive
        // for the whole walk; `hwnd` is a window EnumWindows gives.
        unsafe {
            let found = &mut *(pids as *mut super::Windows);
            if let Some(pid) = visible_window_pid(hwnd) {
                found.windowed.insert(pid);
            }
            if let Some(pid) = app_window_pid(hwnd) {
                found.apps.insert(pid);
                if IsHungAppWindow(hwnd) != 0 {
                    found.hung.insert(pid);
                }
            }
        }
        1
    }
    let mut found = super::Windows::default();
    // SAFETY: the callback only touches `found`, which outlives the call.
    unsafe { EnumWindows(Some(each), &mut found as *mut _ as LPARAM) };
    found
}

/// Said when Bring to front finds no window to bring up or Windows refuses.
pub const FRONT_FAILED: &str = "Windows could not bring this process's window to the front.";

/// The windows of one process: this system does not list them.
pub fn windows_of_process(_pid: u32) -> Option<super::ProcessWindows> {
    None
}

/// The name a process is listed under: its short name as it is.
pub fn process_name(short: &str, _exe: &str) -> String {
    short.to_string()
}
