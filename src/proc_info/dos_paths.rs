//! Windows: kernel paths as the user knows them. The open-resources reader
//! and the file activity trace both name files by their NT device paths;
//! these turn them into drive-letter paths.

/// The NT names of the drives ("\Device\HarddiskVolume3" → "C:"), for
/// [`dos_path`].
pub fn drive_devices() -> Vec<(String, String)> {
    use windows_sys::Win32::Storage::FileSystem::QueryDosDeviceW;
    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let drive = format!("{}:", letter as char);
        let name = crate::win_ffi::wide(&drive);
        let mut target = vec![0u16; 1024];
        // SAFETY: `name` is NUL-terminated and `target` holds 1024 units.
        let n = unsafe { QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), target.len() as u32) } as usize;
        if n > 0 {
            let device = String::from_utf16_lossy(&target[..n.min(target.len())]);
            let device = device.split('\0').next().unwrap_or_default().to_string();
            if !device.is_empty() {
                out.push((device, drive));
            }
        }
    }
    out
}

/// A kernel path as the user knows it: "\Device\HarddiskVolume3\x" →
/// "C:\x" with `drives` from [`drive_devices`]; other names as they are.
pub fn dos_path(name: &str, drives: &[(String, String)]) -> String {
    let lower = name.to_ascii_lowercase();
    drives
        .iter()
        .find(|(device, _)| lower.starts_with(&device.to_ascii_lowercase()) && name[device.len()..].starts_with('\\'))
        .map_or_else(|| name.to_string(), |(device, drive)| format!("{drive}{}", &name[device.len()..]))
}
