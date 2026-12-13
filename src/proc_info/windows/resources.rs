//! Windows: what a process holds, read from it: its command line and
//! environment (from its PEB) and its open handles (the system's handle
//! list, each named by duplicating it).

use super::*;
use super::super::windows_handle_names::{name_each, Named};
use super::super::{Missing, Resource, ResourceKind};
use crate::win_ffi::Handle;
use windows_sys::Win32::Foundation::{DuplicateHandle, GetLastError, DUPLICATE_SAME_ACCESS, HANDLE};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, PROCESS_DUP_HANDLE, PROCESS_VM_READ};

#[link(name = "kernel32")]
extern "system" {
    // Declared here rather than through windows-sys, whose
    // Diagnostics_Debug feature this crate does not turn on.
    fn ReadProcessMemory(process: HANDLE, base: *const c_void, buf: *mut c_void, size: usize, read: *mut usize) -> i32;
}

/// NtQueryInformationProcess and NtQueryObject share this shape.
type HandleQuery = unsafe extern "system" fn(HANDLE, u32, *mut c_void, u32, *mut u32) -> i32;

/// An ntdll export with the `HandleQuery` shape, by name.
fn ntdll_query(name: &std::ffi::CStr) -> Option<HandleQuery> {
    let lib = crate::win_ffi::wide("ntdll.dll");
    // SAFETY: `lib` is NUL-terminated and ntdll is loaded in every
    // process; the export named has the `HandleQuery` signature (the
    // callers name only NtQueryInformationProcess and NtQueryObject).
    unsafe {
        let h = GetModuleHandleW(lib.as_ptr());
        if h.is_null() {
            return None;
        }
        GetProcAddress(h, name.as_ptr().cast()).map(|f| std::mem::transmute::<usize, HandleQuery>(f as usize))
    }
}

/// ProcessBasicInformation, for NtQueryInformationProcess.
const PROCESS_BASIC_INFORMATION: u32 = 0;
/// SystemExtendedHandleInformation, for NtQuerySystemInformation.
const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
/// ObjectNameInformation and ObjectTypeInformation, for NtQueryObject.
const OBJECT_NAME_INFORMATION: u32 = 1;
const OBJECT_TYPE_INFORMATION: u32 = 2;
/// STATUS_BUFFER_OVERFLOW: the name did not fit.
const BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
/// GetExitCodeProcess's code for a process still running.
const STILL_ACTIVE: u32 = 259;
/// The longest environment block read (4 MiB).
const MAX_ENVIRONMENT: usize = 4 << 20;

/// UNICODE_STRING: a length in bytes and an address.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct UStr {
    len: u16,   // 0x00 / 0x00
    max: u16,   // 0x02 / 0x02
    buf: usize, // 0x08 / 0x04
}

/// PROCESS_BASIC_INFORMATION.
#[repr(C)]
#[allow(dead_code)]
struct BasicInfo {
    exit_status: i32,   // 0x00 / 0x00
    peb: usize,         // 0x08 / 0x04
    affinity: usize,    // 0x10 / 0x08
    base_priority: i32, // 0x18 / 0x0c
    pid: usize,         // 0x20 / 0x10
    parent: usize,      // 0x28 / 0x14
}

/// The start of the PEB, up to ProcessParameters.
#[repr(C)]
#[allow(dead_code)]
struct PebHead {
    inherited_address_space: u8, // 0x00 / 0x00
    read_image_file_exec_options: u8,
    being_debugged: u8,
    bit_field: u8,
    mutant: usize,             // 0x08 / 0x04
    image_base: usize,         // 0x10 / 0x08
    ldr: usize,                // 0x18 / 0x0c
    process_parameters: usize, // 0x20 / 0x10
}

/// RTL_DRIVE_LETTER_CURDIR.
#[repr(C)]
#[allow(dead_code)]
struct DriveDir {
    flags: u16,
    length: u16,
    time_stamp: u32,
    dos_path: UStr,
}

/// RTL_USER_PROCESS_PARAMETERS up to EnvironmentSize (Vista and later).
#[repr(C)]
#[allow(dead_code)]
struct Params {
    maximum_length: u32,       // 0x00 / 0x00
    length: u32,               // 0x04 / 0x04
    flags: u32,                // 0x08 / 0x08
    debug_flags: u32,          // 0x0c / 0x0c
    console_handle: usize,     // 0x10 / 0x10
    console_flags: u32,        // 0x18 / 0x14
    std_in: usize,             // 0x20 / 0x18
    std_out: usize,            // 0x28 / 0x1c
    std_err: usize,            // 0x30 / 0x20
    current_directory: UStr,   // 0x38 / 0x24 (CURDIR.DosPath)
    current_directory_handle: usize, // 0x48 / 0x2c
    dll_path: UStr,            // 0x50 / 0x30
    image_path: UStr,          // 0x60 / 0x38
    command_line: UStr,        // 0x70 / 0x40
    environment: usize,        // 0x80 / 0x48
    starting: [u32; 9],        // 0x88 / 0x4c (StartingX … ShowWindowFlags)
    window_title: UStr,        // 0xb0 / 0x70
    desktop_info: UStr,        // 0xc0 / 0x78
    shell_info: UStr,          // 0xd0 / 0x80
    runtime_data: UStr,        // 0xe0 / 0x88
    drive_dirs: [DriveDir; 32], // 0xf0 / 0x90
    environment_size: usize,   // 0x3f0 / 0x290
}

/// SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX: one handle of the system's list
/// (after a two-word head: the count and a reserved word).
#[repr(C)]
#[allow(dead_code)]
struct HandleEntry {
    object: usize,      // 0x00 / 0x00
    pid: usize,         // 0x08 / 0x04
    value: usize,       // 0x10 / 0x08
    access: u32,        // 0x18 / 0x0c
    back_trace: u16,    // 0x1c / 0x10
    type_index: u16,    // 0x1e / 0x12
    attributes: u32,    // 0x20 / 0x14
    reserved: u32,      // 0x24 / 0x18
}

/// Checks each struct's field offsets and size: (x64, x86).
macro_rules! layouts {
    ($($ty:ident { $($field:ident: $x64:literal, $x86:literal;)* } size $s64:literal, $s86:literal;)*) => {
        #[cfg(target_pointer_width = "64")]
        const _: () = {
            $($(assert!(std::mem::offset_of!($ty, $field) == $x64);)* assert!(std::mem::size_of::<$ty>() == $s64);)*
        };
        #[cfg(target_pointer_width = "32")]
        const _: () = {
            $($(assert!(std::mem::offset_of!($ty, $field) == $x86);)* assert!(std::mem::size_of::<$ty>() == $s86);)*
        };
    };
}
layouts! {
    UStr { len: 0x00, 0x00; max: 0x02, 0x02; buf: 0x08, 0x04; } size 0x10, 0x08;
    BasicInfo { exit_status: 0x00, 0x00; peb: 0x08, 0x04; affinity: 0x10, 0x08; base_priority: 0x18, 0x0c; pid: 0x20, 0x10; parent: 0x28, 0x14; } size 0x30, 0x18;
    PebHead { mutant: 0x08, 0x04; image_base: 0x10, 0x08; ldr: 0x18, 0x0c; process_parameters: 0x20, 0x10; } size 0x28, 0x14;
    DriveDir { flags: 0x00, 0x00; length: 0x02, 0x02; time_stamp: 0x04, 0x04; dos_path: 0x08, 0x08; } size 0x18, 0x10;
    Params {
        console_handle: 0x10, 0x10; console_flags: 0x18, 0x14; std_in: 0x20, 0x18; std_err: 0x30, 0x20;
        current_directory: 0x38, 0x24; current_directory_handle: 0x48, 0x2c; dll_path: 0x50, 0x30; image_path: 0x60, 0x38;
        command_line: 0x70, 0x40; environment: 0x80, 0x48; starting: 0x88, 0x4c; window_title: 0xb0, 0x70;
        runtime_data: 0xe0, 0x88; drive_dirs: 0xf0, 0x90; environment_size: 0x3f0, 0x290;
    } size 0x3f8, 0x294;
    HandleEntry {
        object: 0x00, 0x00; pid: 0x08, 0x04; value: 0x10, 0x08; access: 0x18, 0x0c; back_trace: 0x1c, 0x10;
        type_index: 0x1e, 0x12; attributes: 0x20, 0x14; reserved: 0x24, 0x18;
    } size 0x28, 0x1c;
}

/// Opens the process for `access`: a refusal is `Denied`, a PID no
/// longer running is `Exited` (also when the process has ended but is
/// still held open by someone).
fn open(pid: u32, access: u32) -> Result<Handle, Missing> {
    // SAFETY: OpenProcess takes plain values; the error code is read
    // right after the failed call; the exit code is an out-param.
    unsafe {
        let h = OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Err(match GetLastError() {
                5 => Missing::Denied,
                87 => Missing::Exited,
                _ => Missing::Unavailable,
            });
        }
        let h = Handle(h);
        let mut code = 0u32;
        if GetExitCodeProcess(h.0, &mut code) != 0 && code != STILL_ACTIVE {
            return Err(Missing::Exited);
        }
        Ok(h)
    }
}

/// Reads a `T` (plain integers only) from the process at `at`.
fn read_struct<T>(h: &Handle, at: usize) -> Option<T> {
    // SAFETY: every `T` used here is a repr(C) struct of integers, so
    // all-zero and any bytes read are valid values; the buffer is
    // exactly `size_of::<T>()` writable bytes.
    unsafe {
        let mut v: T = std::mem::zeroed();
        let mut got = 0usize;
        let size = std::mem::size_of::<T>();
        let ok = ReadProcessMemory(h.0, at as *const c_void, (&mut v as *mut T).cast(), size, &mut got) != 0;
        (ok && got == size).then_some(v)
    }
}

/// Reads `count` UTF-16 units from the process at `at`.
/// No units (an empty CommandLine, whose buffer may be null) read as
/// an empty text without asking.
fn read_units(h: &Handle, at: usize, count: usize) -> Option<Vec<u16>> {
    if count == 0 {
        return Some(Vec::new());
    }
    let mut out = vec![0u16; count];
    let mut got = 0usize;
    // SAFETY: `out` is writable for `count * 2` bytes.
    let ok = unsafe { ReadProcessMemory(h.0, at as *const c_void, out.as_mut_ptr().cast(), count * 2, &mut got) != 0 };
    (ok && got == count * 2).then_some(out)
}

/// The end of the page holding `from` and how many whole UTF-16 units
/// lie before it; `None` at the top of the address space.
fn page_step(from: usize) -> Option<(usize, usize)> {
    let page_end = (from | 0xfff).checked_add(1)?;
    Some((page_end, (page_end - from) / 2))
}

/// The environment block at `at`, read a page at a time up to its
/// closing double NUL (its recorded size can lag behind a change).
fn read_environment(h: &Handle, at: usize) -> Option<Vec<u16>> {
    let mut block: Vec<u16> = Vec::new();
    let mut from = at;
    loop {
        let Some((page_end, units)) = page_step(from) else {
            return (!block.is_empty()).then_some(block);
        };
        let Some(part) = read_units(h, from, units) else {
            return (!block.is_empty()).then_some(block);
        };
        let scan = block.len().saturating_sub(1);
        block.extend_from_slice(&part);
        if let Some(end) = block[scan..].windows(2).position(|w| w == [0, 0]) {
            block.truncate(scan + end + 2);
            return Some(block);
        }
        if block.len() * 2 >= MAX_ENVIRONMENT {
            return Some(block);
        }
        from = page_end;
    }
}

/// The command line and the environment from their raw units, each on
/// its own: one that could not be read does not hide the other.
fn parts(command: Option<Vec<u16>>, environment: Option<Vec<u16>>) -> super::super::CommandAndEnvironment {
    (
        command.map(|u| String::from_utf16_lossy(&u)).ok_or(Missing::Unavailable),
        environment.map(|e| parse_environment(&e)).ok_or(Missing::Unavailable),
    )
}

/// The variables of an environment block (UTF-16 "NAME=VALUE" strings,
/// each ending in a NUL, the block in two). Names may start with "="
/// (the per-drive current folders).
fn parse_environment(block: &[u16]) -> Vec<(String, String)> {
    block
        .split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(|s| {
            let s = String::from_utf16_lossy(s);
            match s.char_indices().skip(1).find(|&(_, c)| c == '=') {
                Some((i, _)) => (s[..i].to_string(), s[i + 1..].to_string()),
                None => (s, String::new()),
            }
        })
        .collect()
}

pub fn command_line_and_environment(pid: u32) -> super::super::CommandAndEnvironment {
    match process_parameters(pid) {
        Ok((h, params)) => {
            let cmd = &params.command_line;
            parts(read_units(&h, cmd.buf, cmd.len as usize / 2), read_environment(&h, params.environment))
        }
        Err(m) => (Err(m), Err(m)),
    }
}

/// The process opened for reading and its RTL_USER_PROCESS_PARAMETERS.
fn process_parameters(pid: u32) -> Result<(Handle, Params), Missing> {
    let h = open(pid, PROCESS_VM_READ)?;
    let query = ntdll_query(c"NtQueryInformationProcess").ok_or(Missing::Unavailable)?;
    // SAFETY: all-zero is a valid BasicInfo (integers only).
    let mut basic: BasicInfo = unsafe { std::mem::zeroed() };
    let mut len = 0u32;
    // SAFETY: `basic` is writable for its size and `len` is an out-param.
    let status = unsafe { query(h.0, PROCESS_BASIC_INFORMATION, (&mut basic as *mut BasicInfo).cast(), std::mem::size_of::<BasicInfo>() as u32, &mut len) };
    if status < 0 || basic.peb == 0 {
        return Err(Missing::Unavailable);
    }
    let peb: PebHead = read_struct(&h, basic.peb).ok_or(Missing::Unavailable)?;
    let params: Params = read_struct(&h, peb.process_parameters).ok_or(Missing::Unavailable)?;
    Ok((h, params))
}

/// The system's handle list as raw words; `None` when it cannot be read.
fn handle_list() -> Option<Vec<u64>> {
    let query = query()?;
    let mut buf = vec![0u64; 4 << 20 >> 3];
    loop {
        let bytes = (buf.len() * 8) as u32;
        let mut len = 0u32;
        // SAFETY: the buffer is writable for `bytes` bytes and `len` is a
        // valid out-param.
        let status = unsafe { query(SYSTEM_EXTENDED_HANDLE_INFORMATION, buf.as_mut_ptr() as *mut c_void, bytes, &mut len) };
        if status == LENGTH_MISMATCH && buf.len() < 512 << 20 >> 3 {
            buf = vec![0; (len as usize).max(bytes as usize * 2).div_ceil(8) + 8192];
            continue;
        }
        return (status >= 0).then_some(buf);
    }
}

/// Whether `s` holds text lying wholly in `start..end`, at an address a
/// `u16` slice may start at.
fn text_fits(s: &UStr, start: usize, end: usize) -> bool {
    s.len != 0 && s.buf.is_multiple_of(2) && s.buf >= start && s.buf.checked_add(s.len as usize).is_some_and(|e| e <= end)
}

/// What NtQueryObject says for `class` about `h`: the UNICODE_STRING
/// that leads both the name and the type answers.
fn object_text(h: HANDLE, class: u32) -> Option<String> {
    let query = ntdll_query(c"NtQueryObject")?;
    let mut buf = vec![0u64; 0x1000 >> 3];
    loop {
        let mut len = 0u32;
        let bytes = (buf.len() * 8) as u32;
        // SAFETY: the buffer is writable for `bytes` bytes and `len` is a
        // valid out-param.
        let status = unsafe { query(h, class, buf.as_mut_ptr().cast(), bytes, &mut len) };
        if (status == LENGTH_MISMATCH || status == BUFFER_OVERFLOW) && len > bytes && len < 1 << 20 {
            buf = vec![0; (len as usize).div_ceil(8) + 1];
            continue;
        }
        if status < 0 {
            return None;
        }
        // SAFETY: on success the buffer starts with a UNICODE_STRING
        // whose text lies in this same buffer, `len` bytes long.
        let s = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const UStr) };
        let start = buf.as_ptr() as usize;
        let end = start + buf.len() * 8;
        if !text_fits(&s, start, end) {
            return Some(String::new());
        }
        // SAFETY: the text was checked to lie inside `buf`, aligned.
        let units = unsafe { std::slice::from_raw_parts(s.buf as *const u16, s.len as usize / 2) };
        return Some(String::from_utf16_lossy(units));
    }
}

/// A handle duplicated into this process, which the name helper may
/// own on another thread.
struct Dup(Handle);
// SAFETY: a kernel handle is a process-wide value, usable from any
// thread; `Dup` owns it alone and closes it once.
unsafe impl Send for Dup {}

/// A handle's NT name as the Inspector lists it: drive paths for
/// files, HKLM / HKU for keys, sockets and pipes as named.
fn resource(kind: ResourceKind, name: String, drives: &[(String, String)]) -> Resource {
    let lower = name.to_ascii_lowercase();
    match kind {
        ResourceKind::Key => {
            let short = [(r"\registry\machine", "HKLM"), (r"\registry\user", "HKU")]
                .iter()
                .find(|(nt, _)| lower.starts_with(nt))
                .map(|(nt, hive)| format!("{hive}{}", &name[nt.len()..]));
            Resource { kind, name: short.unwrap_or(name) }
        }
        _ if lower.starts_with(r"\device\afd") || lower.starts_with(r"\device\namedpipe") => Resource { kind: ResourceKind::Socket, name },
        _ => Resource { kind, name: super::super::dos_paths::dos_path(&name, drives) },
    }
}

pub fn open_resources(pid: u32, each: std::time::Duration) -> Result<Vec<Resource>, Missing> {
    let target = open(pid, PROCESS_DUP_HANDLE)?;
    let list = handle_list().ok_or(Missing::Unavailable)?;
    let base = list.as_ptr() as *const u8;
    let total = list.len() * 8;
    // SAFETY: the list starts with its handle count.
    let count = unsafe { std::ptr::read_unaligned(base as *const usize) };
    let head = 2 * std::mem::size_of::<usize>();
    let size = std::mem::size_of::<HandleEntry>();
    let count = count.min(total.saturating_sub(head) / size);
    // Each type is asked once: "File" and "Key" are listed.
    let mut types: HashMap<u16, Option<ResourceKind>> = HashMap::new();
    let mut kinds = Vec::new();
    let mut dups = Vec::new();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no close.
    let me = unsafe { GetCurrentProcess() };
    for i in 0..count {
        // SAFETY: entry `i` lies inside the list (count was clamped to it).
        let e = unsafe { std::ptr::read_unaligned(base.add(head + i * size) as *const HandleEntry) };
        if e.pid != pid as usize || types.get(&e.type_index) == Some(&None) {
            continue;
        }
        let mut dup: HANDLE = std::ptr::null_mut();
        // SAFETY: `target` was opened with PROCESS_DUP_HANDLE and `dup`
        // is an out-param; a failure leaves it null.
        if unsafe { DuplicateHandle(target.0, e.value as HANDLE, me, &mut dup, 0, 0, DUPLICATE_SAME_ACCESS) } == 0 || dup.is_null() {
            continue;
        }
        let dup = Handle(dup);
        // A type query does not block, unlike a name query.
        let kind = *types.entry(e.type_index).or_insert_with(|| match object_text(dup.0, OBJECT_TYPE_INFORMATION).as_deref() {
            Some("File") => Some(ResourceKind::File),
            Some("Key") => Some(ResourceKind::Key),
            _ => None,
        });
        if let Some(kind) = kind {
            kinds.push(kind);
            dups.push(Dup(dup));
        }
    }
    let names = name_each(dups, std::sync::Arc::new(|d: &Dup| object_text(d.0 .0, OBJECT_NAME_INFORMATION)), each);
    let drives = super::super::dos_paths::drive_devices();
    let mut out: Vec<Resource> = kinds
        .into_iter()
        .zip(names)
        .filter_map(|(kind, named)| match named {
            Named::Name(name) => Some(resource(kind, name, &drives)),
            Named::Nameless => None,
            Named::Stuck => Some(Resource { kind, name: "Unavailable".into() }),
        })
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_step_stops_at_the_top_of_the_address_space() {
        assert_eq!(page_step(0x1000), Some((0x2000, 0x800)));
        assert_eq!(page_step(0x1ffe), Some((0x2000, 1)));
        assert_eq!(page_step(usize::MAX - 1), None, "the last page has no end to step to");
    }

    #[test]
    fn reading_no_units_gives_an_empty_text_even_at_a_null_buffer() {
        let h = open(std::process::id(), PROCESS_VM_READ).expect("the test's own process");
        assert_eq!(read_units(&h, 0, 0), Some(Vec::new()));
    }

    #[test]
    fn an_object_name_at_an_odd_address_is_not_read_as_text() {
        let s = |buf: usize, len: u16| UStr { len, max: len, buf };
        assert!(text_fits(&s(0x1000, 4), 0x1000, 0x1010));
        assert!(!text_fits(&s(0x1001, 4), 0x1000, 0x1010), "odd address");
        assert!(!text_fits(&s(0x100e, 4), 0x1000, 0x1010), "past the end");
        assert!(!text_fits(&s(0x1000, 0), 0x1000, 0x1010), "empty");
    }

    #[test]
    fn an_unreadable_environment_does_not_hide_the_command_line() {
        let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let (command, environment) = parts(Some(units("app.exe --x")), None);
        assert_eq!(command, Ok("app.exe --x".to_string()));
        assert_eq!(environment, Err(Missing::Unavailable));
        let (command, environment) = parts(None, Some(units("A=1\0\0")));
        assert_eq!(command, Err(Missing::Unavailable));
        assert_eq!(environment, Ok(vec![("A".to_string(), "1".to_string())]));
    }
}
