//! The Windows Drivers adapter: today's SetupDi, service-manager and file-version
//! code, moved unchanged, and the driver actions (in `windows_actions`).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::store::StorePackage;
use super::filters::FilterRead;
use super::DriversAdapter;
use super::windows_actions as actions;
use crate::availability::{declares, SystemFacility};
use crate::platform::ProcessRunner;

/// The system facilities the Drivers adapter implements on Windows: the
/// driver store and the filter drivers (their tabs are shown from this).
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::DriverStore, SystemFacility::FilterDrivers];

/// The reasons the adapter names for a missing system facility here: none.
pub const REASONS: &[(SystemFacility, &str)] = &[];

/// The Drivers adapter on Windows: it reads through the system's own
/// interfaces (SetupDi, the service manager, the filter manager) and
/// `pnputil`, and runs its actions' PowerShell jobs through the program
/// runner of the add-on context.
pub struct SystemAdapter {
    runner: Arc<dyn ProcessRunner>,
}

impl SystemAdapter {
    /// Windows offers every driver action family, and reads the driver
    /// store and the filter drivers where [`FACILITIES`] declares them.
    pub const OFFERED: Offered = Offered {
        reads_store: declares(FACILITIES, SystemFacility::DriverStore),
        reads_filters: declares(FACILITIES, SystemFacility::FilterDrivers),
        ..Offered::ALL
    };

    /// The adapter over the add-on context's program runner.
    pub fn from_context(ctx: &crate::platform::AddonContext) -> Self {
        SystemAdapter { runner: ctx.runner() }
    }
}

impl DriversAdapter for SystemAdapter {
    fn offers(&self) -> Offered {
        Self::OFFERED
    }
    fn search_updates(&self, halt: &AtomicBool) -> Search {
        actions::search_updates(self.runner.as_ref(), halt)
    }
    fn install_updates(&self, ids: &[String], restore_point: bool) -> Outcome<UpdatesInstalled> {
        actions::install_updates(self.runner.as_ref(), ids, restore_point)
    }
    fn install_package(&self, path: &str, restore_point: bool) -> Outcome<Told> {
        actions::install_package(self.runner.as_ref(), path, restore_point)
    }
    fn remove_packages(&self, names: &[String], force: bool, restore_point: bool) -> Outcome<PackageRuns> {
        actions::remove_packages(self.runner.as_ref(), names, force, restore_point)
    }
    fn export_packages(&self, names: &[String], folder: &str) -> Outcome<PackageRuns> {
        actions::export_packages(self.runner.as_ref(), names, folder)
    }
    fn device_action(&self, action: DeviceAction, instance_id: &str, restore_point: bool) -> Outcome<Told> {
        actions::device_action(self.runner.as_ref(), action, instance_id, restore_point)
    }
    fn scan_hardware(&self) -> Outcome<Told> {
        actions::scan_hardware(self.runner.as_ref())
    }
    fn unload(&self, service: &str) -> Outcome<Told> {
        actions::unload(self.runner.as_ref(), service)
    }

    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        imp::list_devices()
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        imp::list_kernel()
    }
    fn security(&self) -> SecurityReading {
        imp::read_security()
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        imp::read_store()
    }
    fn filters(&self) -> FilterRead {
        imp::list_filters()
    }
    fn signature(&self, path: &str) -> super::signature::Signature {
        super::signature::check(path)
    }
}

#[cfg(test)]
mod adapter_tests {
    use super::*;
    use crate::platform::{AddonContext, Launch};

    #[test]
    fn the_adapter_runs_its_actions_through_the_add_on_contexts_runner() {
        let (ctx, runner) = AddonContext::recording();
        let adapter = SystemAdapter::from_context(&ctx);
        runner.answer(crate::platform::elevation_cancelled());
        assert_eq!(adapter.unload("acme"), Outcome::Cancelled(actions::CANCELLED_TEXT.into()));
        assert!(matches!(&runner.launches()[..], [Launch::RunElevated { program, .. }] if program == "powershell.exe"));
    }

    #[test]
    fn windows_offers_every_action_family_the_driver_store_and_the_filter_drivers() {
        let (ctx, _) = AddonContext::recording();
        assert_eq!(SystemAdapter::from_context(&ctx).offers(), Offered::ALL);
    }
}

// What the add-on says on Windows.

/// What the add-on does.
pub const DESCRIPTION: &str = "Installed drivers, their versions and available updates.";

/// The note under its requirements in Settings › Add-ons.
pub const NEEDS: &str = "Searching for driver updates needs the internet and the Windows Update service. \
Administrator rights are asked through UAC only to install, scan for hardware changes, unload drivers, \
remove driver packages, back up drivers, disable, enable, restart or roll back a device, and create a restore point \
(with PowerShell, pnputil and sc): do not start this app as administrator. \
Reading the lists, problems, signatures, driver store, security settings and filter drivers needs normal rights only. \
\nThe internet is also used by \"Look up on VirusTotal\", which is off by default and sends only a file's SHA-256.";

/// The internet and Windows Update for the search, administrator rights
/// only to install, scan and unload.
pub fn requirements() -> crate::addons::Requirements {
    crate::addons::Requirements { admin: true, network: true, programs: &["PowerShell", "pnputil", "sc"], note: Some(NEEDS), ..crate::addons::Requirements::default() }
}

/// The tab of the drivers that come with the system.
pub const BUILTIN_TAB: &str = "Windows built-in";

/// The Drivers page's words on Windows.
pub const WORDS: super::page::PageWords = super::page::PageWords {
    kernel_drivers_tile: "Registered with Windows",
    kernel_third_party_tile: "Not shipped by Microsoft",
    kernel_reading: "Asking the service control manager for every driver registered on this machine.",
    nothing_reported: "Windows published no driver registrations.",
    store_nothing_reported: "Windows reported no third-party driver packages.",
    store_inbox_note: "Inbox (Microsoft) package: not offered for removal.",
    store_strip_note: "Read without administrator rights. Microsoft inbox packages are never offered for removal.",
    shipped_with_system: Some("With Windows"),
    driver_row: "Service",
    no_driver: None,
    update_column: "Windows Update",
    restart_to_finish: "Restart Windows to finish installing drivers.",
    admin_prompt: "Windows asks for administrator permission",
    unload_asked: "Windows will be asked to stop \"{0}\".",
    updates: super::page::UpdateWords {
        check_on_open: "Check Windows Update when the page opens",
        select_hint: "Select a driver to see its details and what Windows Update offers for it.",
        all_up_to_date: "All drivers are up to date on Windows Update",
        check_explained: "Checking compares every driver with Windows Update. It takes up to a minute and needs no administrator rights.",
        searches: "Searches Windows Update",
        download_from: "From {0}, released {1}. {2} download from Windows Update.",
        also_offers: "Windows Update also offers {0} {1}, {2}",
        older_offer: "Windows Update offers the older {0}",
        not_compared: "Not compared with Windows Update yet.",
        newer_available: "A newer driver is on Windows Update",
        older_than_this: "Windows Update offers {0}, which is older than this one.",
        nothing_newer: "Nothing newer on Windows Update",
        offered_column: "On Windows Update",
        maker_first: "Graphics drivers usually reach {0}'s site before Windows Update.",
        maker_may: "This driver is from {0}. Windows Update has nothing newer; the maker's site may.",
        older_confirm: "Windows Update offers {0} ({1}).",
        install_confirm: "Windows Update will download and install {0}.",
        details_line: "Windows Update offers: {0} ({1}, {2})",
        not_checked: "Drivers have not been checked for updates yet",
        ready_noun: "newer driver",
        update_noun: "driver update",
        install_title: "Install driver updates?",
        install_warning: None,
    },
};

/// The engine's words on Windows.
pub const ENGINE: super::engine::EngineWords = super::engine::EngineWords {
    searching: "Checking Windows Update for driver updates\u{2026}",
    search_failed: "Could not check Windows Update",
    confirm_prompt: "confirm the Windows prompt",
    started_at_boot: "Not offered: Windows loaded it at boot, and the kernel refuses to stop a driver it started itself.",
    unload_asks_rights: "Needs administrator rights (Windows will ask); most drivers refuse the request while the system runs.",
    enable_consequence: "Windows starts the device again.",
    rollback_consequence: "Windows goes back to the previous driver it kept for this device.",
    system_restarts: "Windows restarts",
    ships_with_system: "it ships with Windows",
};

/// The name of the first setting.
pub const MEMORY_INTEGRITY: &str = "Memory integrity";
/// The name of the second setting.
pub const BLOCKLIST: &str = "Vulnerable driver blocklist";
/// The link the band opens: Windows Security's core isolation page.
pub const CORE_ISOLATION_LINK: &str = "windowsdefender://coreisolation";

/// The Security band: Memory integrity and the vulnerable driver blocklist.
pub const SECURITY: super::engine::SecurityWords = super::engine::SecurityWords {
    first: MEMORY_INTEGRITY,
    second: BLOCKLIST,
    both_unreadable: "Windows did not let us read these settings, so we do not guess.",
    first_unreadable: "Windows did not let us read Memory integrity, so we do not guess.",
    second_unreadable: "Windows did not let us read the vulnerable driver blocklist, so we do not guess.",
    first_off: "Memory integrity is off: Windows does not isolate the kernel from unsafe code.",
    second_off: "The blocklist is off: Windows does not block known vulnerable drivers.",
    link: Some(("Open Windows Security", CORE_ISOLATION_LINK)),
    read_only: "Read-only: change them in Windows Security.",
};

mod imp {
    use super::super::engine::*;
    use super::super::windows_listing::*;
    use super::StorePackage;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    use windows_sys::Win32::Devices::Properties::*;
    use windows_sys::Win32::Foundation::DEVPROPKEY;
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Services::*;

    /// One DWORD of HKLM, opened with read rights only (no write path);
    /// `None` when the key or the value does not exist (Windows was never told).
    fn read_dword(subkey: &str, name: &str) -> Option<Reading> {
        use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
        let missing = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        match winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(subkey, KEY_READ) {
            Err(e) if missing(&e) => None,
            Err(e) => Some(Reading::Failed(e.to_string())),
            Ok(key) => match key.get_value::<u32, _>(name) {
                Ok(v) => Some(Reading::Value(v)),
                Err(e) if missing(&e) => None,
                Err(e) => Some(Reading::Failed(e.to_string())),
            },
        }
    }

    /// Memory integrity and the vulnerable-driver blocklist.
    pub fn read_security() -> SecurityReading {
        SecurityReading {
            kernel_isolation: memory_integrity_reading(read_dword(r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity", "Enabled")),
            // Microsoft turns the blocklist on by default from build 22621,
            // so a missing value is read together with the build.
            signing_policy: blocklist_reading(read_dword(r"SYSTEM\CurrentControlSet\Control\CI\Config", "VulnerableDriverBlocklistEnable"), read_build),
        }
    }

    /// The Windows build number (`CurrentBuildNumber`), read-only.
    fn read_build() -> Result<u32, String> {
        use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
        let key = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", KEY_READ).map_err(|e| e.to_string())?;
        let text: String = key.get_value("CurrentBuildNumber").map_err(|e| e.to_string())?;
        text.trim().parse().map_err(|_| format!("unexpected build number \"{text}\""))
    }

    // ------------------------------------------------------- driver store

    /// The folder of a package in the driver store, from the registry's
    /// driver database ("oem42.inf" -> `nv_dispi.inf_amd64_0123456789abcdef`).
    fn registered_folder(published: &str) -> Option<String> {
        use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
        let key = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey_with_flags(format!(r"SYSTEM\DriverDatabase\DriverInfFiles\{published}"), KEY_READ)
            .ok()?;
        key.get_value::<Vec<String>, _>("").ok().and_then(|v| v.into_iter().find(|s| !s.is_empty())).or_else(|| key.get_value::<String, _>("").ok().filter(|s| !s.is_empty()))
    }

    /// The folder of a package: the registry's answer when it has one (it
    /// does not for every package), else the only folder of that INF, else
    /// the one whose INF is the very file Windows keeps as `INF\oemNN.inf`.
    fn store_folder(published: &str, original: &str, folders: &[String], windir: &std::path::Path, repository: &std::path::Path) -> Option<String> {
        if let Some(f) = registered_folder(published) {
            return Some(f);
        }
        let prefix = format!("{}_", original.to_lowercase());
        let mut same = folders.iter().filter(|f| f.to_lowercase().starts_with(&prefix));
        let (first, second) = (same.next()?, same.next());
        if second.is_none() {
            return Some(first.clone());
        }
        let kept = std::fs::read(windir.join("INF").join(published)).ok()?;
        folders.iter().filter(|f| f.to_lowercase().starts_with(&prefix)).find(|f| std::fs::read(repository.join(f).join(original)).is_ok_and(|b| b == kept)).cloned()
    }

    /// The bytes of the files under `dir`.
    fn folder_size(dir: &std::path::Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
        entries
            .flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => folder_size(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    }

    /// The driver packages Windows keeps: `pnputil /enum-drivers /devices
    /// /format xml` with normal rights, then each package's folder measured.
    pub fn read_store() -> Result<Vec<StorePackage>, String> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let out = std::process::Command::new(format!(r"{root}\System32\pnputil.exe"))
            .args(["/enum-drivers", "/devices", "/format", "xml"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("pnputil could not be started: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout);
        let mut packages = super::super::windows_listing::parse_store(&text).map_err(|e| match out.status.code() {
            Some(0) | None => e,
            Some(code) => format!("{e}; pnputil exited with code {code}"),
        })?;
        let repository = std::path::Path::new(&root).join(r"System32\DriverStore\FileRepository");
        let folders: Vec<String> = std::fs::read_dir(&repository).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        for p in &mut packages {
            p.size = store_folder(&p.published, &p.original, &folders, std::path::Path::new(&root), &repository).map(|f| folder_size(&repository.join(f)));
        }
        Ok(packages)
    }

    /// The loaded minifilters, read with `FilterFindFirst`/`FilterFindNext`
    /// (read-only). Without administrator rights Windows refuses: that is
    /// told as such and nothing asks for rights.
    pub fn list_filters() -> super::super::filters::FilterRead {
        use super::super::filters::{failure, parse_entry, sorted, FilterRead, AGGREGATE_STANDARD_INFORMATION, NO_MORE_ITEMS};
        use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::InstallableFileSystems::{FilterFindClose, FilterFindFirst, FilterFindNext};
        let mut buf = vec![0u8; 64 * 1024];
        let (mut got, mut find): (u32, HANDLE) = (0, INVALID_HANDLE_VALUE);
        let mut hr = unsafe { FilterFindFirst(AGGREGATE_STANDARD_INFORMATION, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got, &mut find) };
        if hr == NO_MORE_ITEMS {
            return FilterRead::Filters(Vec::new());
        }
        if hr != 0 {
            return failure(hr);
        }
        let mut list = Vec::new();
        let outcome = loop {
            list.extend(parse_entry(&buf[..(got as usize).min(buf.len())]));
            hr = unsafe { FilterFindNext(find, AGGREGATE_STANDARD_INFORMATION, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got) };
            if hr == NO_MORE_ITEMS {
                break FilterRead::Filters(sorted(std::mem::take(&mut list)));
            }
            if hr != 0 {
                break failure(hr);
            }
        };
        unsafe { FilterFindClose(find) };
        outcome
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    unsafe fn from_wide(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }

    // ------------------------------------------------------- devices

    unsafe fn prop(dn: u32, key: &DEVPROPKEY) -> Option<(u32, Vec<u8>)> {
        let (mut ty, mut size) = (0u32, 0u32);
        CM_Get_DevNode_PropertyW(dn, key, &mut ty, null_mut(), &mut size, 0);
        if size == 0 {
            return None;
        }
        let mut b = vec![0u8; size as usize];
        (CM_Get_DevNode_PropertyW(dn, key, &mut ty, b.as_mut_ptr(), &mut size, 0) == CR_SUCCESS).then_some((ty, b))
    }

    fn utf16(b: &[u8]) -> Vec<u16> {
        b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    }

    unsafe fn prop_str(dn: u32, key: &DEVPROPKEY) -> String {
        match prop(dn, key) {
            Some((DEVPROP_TYPE_STRING, b)) => {
                let w = utf16(&b);
                let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
                String::from_utf16_lossy(&w[..end]).trim().to_string()
            }
            _ => String::new(),
        }
    }

    unsafe fn prop_list(dn: u32, key: &DEVPROPKEY) -> Vec<String> {
        match prop(dn, key) {
            Some((DEVPROP_TYPE_STRING_LIST, b)) => utf16(&b)
                .split(|&c| c == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect(),
            _ => Vec::new(),
        }
    }

    unsafe fn prop_date(dn: u32, key: &DEVPROPKEY) -> String {
        match prop(dn, key) {
            Some((DEVPROP_TYPE_FILETIME, b)) if b.len() >= 8 => {
                let ft = u64::from_le_bytes(b[..8].try_into().unwrap_or([0; 8]));
                if ft == 0 {
                    return String::new();
                }
                // 100 ns ticks since 1601-01-01 → days since 1970-01-01.
                let days = (ft / 864_000_000_000) as i64 - 134_774;
                let (y, m, d) = civil(days);
                format!("{y:04}-{m:02}-{d:02}")
            }
            _ => String::new(),
        }
    }

    /// Days since 1970-01-01 → (year, month, day).
    fn civil(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
    }

    pub fn list_devices() -> Result<Vec<DeviceDriver>, String> {
        let mut out = Vec::new();
        unsafe {
            let mut len = 0u32;
            let cr = CM_Get_Device_ID_List_SizeW(&mut len, null(), CM_GETIDLIST_FILTER_NONE);
            if cr != CR_SUCCESS {
                return Err(format!("the configuration manager could not size the device list (CONFIGRET {cr:#x})"));
            }
            if len == 0 {
                return Ok(out);
            }
            let mut buf = vec![0u16; len as usize];
            let cr = CM_Get_Device_ID_ListW(null(), buf.as_mut_ptr(), len, CM_GETIDLIST_FILTER_NONE);
            if cr != CR_SUCCESS {
                return Err(format!("the configuration manager could not list the devices (CONFIGRET {cr:#x})"));
            }
            for id in buf.split(|&c| c == 0).filter(|s| !s.is_empty()) {
                let mut wid = id.to_vec();
                wid.push(0);
                let mut dn = 0u32;
                if CM_Locate_DevNodeW(&mut dn, wid.as_ptr(), CM_LOCATE_DEVNODE_PHANTOM) != CR_SUCCESS {
                    continue;
                }
                // Devices without a driver package have nothing to update.
                let inf = prop_str(dn, &DEVPKEY_Device_DriverInfPath);
                if inf.is_empty() {
                    continue;
                }
                let (mut status, mut problem) = (0u32, 0u32);
                let present = CM_Get_DevNode_Status(&mut status, &mut problem, dn, 0) == CR_SUCCESS;
                let mut name = prop_str(dn, &DEVPKEY_Device_FriendlyName);
                if name.is_empty() {
                    name = prop_str(dn, &DEVPKEY_Device_DeviceDesc);
                }
                let provider = prop_str(dn, &DEVPKEY_Device_DriverProvider);
                out.push(DeviceDriver {
                    instance_id: String::from_utf16_lossy(id),
                    name,
                    class: prop_str(dn, &DEVPKEY_Device_Class),
                    manufacturer: prop_str(dn, &DEVPKEY_Device_Manufacturer),
                    version: prop_str(dn, &DEVPKEY_Device_DriverVersion),
                    date: prop_date(dn, &DEVPKEY_Device_DriverDate),
                    inf,
                    service: prop_str(dn, &DEVPKEY_Device_Service),
                    hardware_ids: prop_list(dn, &DEVPKEY_Device_HardwareIds),
                    compatible_ids: prop_list(dn, &DEVPKEY_Device_CompatibleIds),
                    present,
                    started: present && status & DN_STARTED != 0,
                    problem: if present && status & DN_HAS_PROBLEM != 0 { problem } else { 0 },
                    third_party: third_party_on_windows(&provider),
                    provider,
                });
            }
        }
        out.sort_by(|a, b| (a.class.to_lowercase(), a.name.to_lowercase()).cmp(&(b.class.to_lowercase(), b.name.to_lowercase())));
        Ok(out)
    }

    // ------------------------------------------------ kernel drivers

    /// "@%SystemRoot%\System32\drivers\tcpipreg.sys,-10110" -> the text it
    /// points to. Some entries carry a stray trailing comma; when nothing
    /// can be loaded the service name stands in.
    fn indirect(s: &str, service: &str) -> String {
        if !s.starts_with('@') {
            return if s.is_empty() { service.to_string() } else { s.to_string() };
        }
        let clean = s.trim_end_matches([',', ';', ' ']);
        for candidate in [s, clean] {
            unsafe {
                let w = wide(candidate);
                let mut out = vec![0u16; 512];
                if windows_sys::Win32::UI::Shell::SHLoadIndirectString(w.as_ptr(), out.as_mut_ptr(), 512, null()) == 0 {
                    let t = from_wide(out.as_ptr());
                    if !t.is_empty() {
                        return t;
                    }
                }
            }
        }
        service.to_string()
    }

    /// "\SystemRoot\System32\drivers\ACPI.sys", "System32\drivers\x.sys",
    /// "\??\C:\…" or nothing → a normal path.
    fn resolve_image(path: &str, service: &str) -> String {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let p = path.trim().trim_matches('"');
        if p.is_empty() {
            return format!(r"{windir}\System32\drivers\{service}.sys");
        }
        let lower = p.to_lowercase();
        if let Some(rest) = lower.strip_prefix(r"\systemroot\") {
            return format!(r"{windir}\{}", &p[p.len() - rest.len()..]);
        }
        if let Some(rest) = p.strip_prefix(r"\??\") {
            return rest.to_string();
        }
        if lower.starts_with("system32\\") || lower.starts_with("syswow64\\") {
            return format!(r"{windir}\{p}");
        }
        p.to_string()
    }

    /// File version ("10.0.26100.1") and CompanyName from the version resource.
    pub fn file_version(path: &str) -> (String, String) {
        unsafe {
            let w = wide(path);
            let mut handle = 0u32;
            let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut handle);
            if size == 0 {
                return (String::new(), String::new());
            }
            let mut data = vec![0u8; size as usize];
            if GetFileVersionInfoW(w.as_ptr(), 0, size, data.as_mut_ptr() as *mut c_void) == 0 {
                return (String::new(), String::new());
            }
            let mut version = String::new();
            let (mut p, mut len): (*mut c_void, u32) = (null_mut(), 0);
            let root = wide("\\");
            if VerQueryValueW(data.as_ptr() as *const c_void, root.as_ptr(), &mut p, &mut len) != 0 && len >= 16 {
                let f = p as *const u32;
                let (ms, ls) = (*f.add(2), *f.add(3));
                version = format!("{}.{}.{}.{}", ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff);
            }
            let mut company = String::new();
            let tr = wide("\\VarFileInfo\\Translation");
            let mut langs: Vec<String> = Vec::new();
            if VerQueryValueW(data.as_ptr() as *const c_void, tr.as_ptr(), &mut p, &mut len) != 0 && len >= 4 {
                let t = p as *const u16;
                langs.push(format!("{:04x}{:04x}", *t, *t.add(1)));
            }
            langs.extend(["040904b0".to_string(), "040904e4".to_string(), "000004b0".to_string()]);
            for l in langs {
                let key = wide(&format!("\\StringFileInfo\\{l}\\CompanyName"));
                if VerQueryValueW(data.as_ptr() as *const c_void, key.as_ptr(), &mut p, &mut len) != 0 && len > 0 {
                    company = from_wide(p as *const u16).trim().to_string();
                    if !company.is_empty() {
                        break;
                    }
                }
            }
            (version, company)
        }
    }

    /// Loaded kernel images with their full paths, from
    /// NtQuerySystemInformation(SystemModuleInformation); None when the
    /// list could not be read.
    fn kernel_modules() -> Option<Vec<LoadedModule>> {
        let mut out = Vec::new();
        unsafe {
            let lib = wide("ntdll.dll");
            let h = LoadLibraryW(lib.as_ptr());
            if h.is_null() {
                return None;
            }
            let f = GetProcAddress(h, b"NtQuerySystemInformation\0".as_ptr())?;
            let query: unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32 = std::mem::transmute(f);
            let mut len = 0u32;
            query(11, null_mut(), 0, &mut len);
            if len == 0 {
                return None;
            }
            let mut buf = vec![0u64; (len as usize + 65536) / 8];
            if query(11, buf.as_mut_ptr() as *mut c_void, (buf.len() * 8) as u32, &mut len) < 0 {
                return None;
            }
            let base = buf.as_ptr() as *const u8;
            let count = *(base as *const u32) as usize;
            // RTL_PROCESS_MODULE_INFORMATION is 296 bytes; the list starts at 8.
            for i in 0..count {
                let e = base.add(8 + i * 296);
                if 8 + (i + 1) * 296 > buf.len() * 8 {
                    break;
                }
                let size = *(e.add(24) as *const u32) as u64;
                let index = *(e.add(32) as *const u16) as u32;
                let path = std::slice::from_raw_parts(e.add(40), 256);
                let end = path.iter().position(|&b| b == 0).unwrap_or(256);
                out.push(LoadedModule { path: String::from_utf8_lossy(&path[..end]).into_owned(), size, index });
            }
        }
        Some(out)
    }

    pub fn list_kernel() -> Result<Vec<KernelDriver>, String> {
        let modules = kernel_modules();
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let mut out = Vec::new();
        unsafe {
            let scm = OpenSCManagerW(null(), null(), SC_MANAGER_ENUMERATE_SERVICE | SC_MANAGER_CONNECT);
            if scm.is_null() {
                return Err(format!("the service control manager could not be opened: {}", std::io::Error::last_os_error()));
            }
            let (mut needed, mut count, mut resume) = (0u32, 0u32, 0u32);
            EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_DRIVER, SERVICE_STATE_ALL, null_mut(), 0, &mut needed, &mut count, &mut resume, null());
            let mut buf = vec![0u8; needed as usize + 4096];
            resume = 0;
            if EnumServicesStatusExW(scm, SC_ENUM_PROCESS_INFO, SERVICE_DRIVER, SERVICE_STATE_ALL, buf.as_mut_ptr(), buf.len() as u32, &mut needed, &mut count, &mut resume, null()) == 0 {
                let e = std::io::Error::last_os_error();
                CloseServiceHandle(scm);
                return Err(format!("the service control manager could not list the driver services: {e}"));
            }
            let items = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize);
            let mut cfg = vec![0u64; 1024];
            for it in items {
                let service = from_wide(it.lpServiceName);
                let st = &it.ServiceStatusProcess;
                let mut d = KernelDriver {
                    display: indirect(&from_wide(it.lpDisplayName), &service),
                    running: st.dwCurrentState == SERVICE_RUNNING,
                    state_code: Some(st.dwCurrentState),
                    kind: kernel_kind_from_type(st.dwServiceType),
                    start_code: None,
                    ..Default::default()
                };
                let mut raw_path = String::new();
                let h = OpenServiceW(scm, it.lpServiceName, SERVICE_QUERY_CONFIG);
                if !h.is_null() {
                    let mut need = 0u32;
                    if QueryServiceConfigW(h, cfg.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW, (cfg.len() * 8) as u32, &mut need) != 0 {
                        let c = &*(cfg.as_ptr() as *const QUERY_SERVICE_CONFIGW);
                        d.start_code = Some(c.dwStartType);
                        raw_path = from_wide(c.lpBinaryPathName);
                        d.group = from_wide(c.lpLoadOrderGroup);
                        if !c.lpDependencies.is_null() {
                            // A list of nul-ended strings ended by an empty one: read up to the double nul.
                            let mut n = 0;
                            while !(*c.lpDependencies.add(n) == 0 && *c.lpDependencies.add(n + 1) == 0) {
                                n += 1;
                            }
                            (d.depends_services, d.depends_groups) = parse_dependencies(std::slice::from_raw_parts(c.lpDependencies, n + 2));
                        }
                    }
                    CloseServiceHandle(h);
                }
                d.start_type = start_type_name(d.start_code);
                d.path = resolve_image(&raw_path, &service);
                if std::path::Path::new(&d.path).exists() {
                    let (v, c) = file_version(&d.path);
                    d.version = v;
                    d.vendor = c;
                }
                d.third_party = third_party_on_windows(&d.vendor);
                if d.is_loaded() {
                    match &modules {
                        Some(list) => {
                            if let Some(m) = find_module(list, &d.path, &windir) {
                                d.image_size = Some(m.size);
                                d.load_index = Some(m.index);
                            }
                        }
                        None => d.modules_unread = true,
                    }
                }
                d.service = service;
                out.push(d);
            }
            CloseServiceHandle(scm);
        }
        out.sort_by_key(|d| d.display.to_lowercase());
        Ok(out)
    }
}

#[cfg(test)]
mod pc_tests {
    use super::*;

    /// Reads this PC's kernel drivers: states, kinds and dependencies are plausible.
    #[test]
    #[ignore = "reads this PC's service control manager"]
    fn this_pc_reports_states_kinds_groups_and_dependencies() {
        let list = SystemAdapter::from_context(&crate::platform::AddonContext::system(crate::availability::Availability::this_system())).kernel().expect("kernel drivers");
        assert!(list.iter().all(|d| d.state_code.is_some()), "every state was read");
        assert!(list.iter().any(|d| d.state_label() == "Running"));
        assert!(list.iter().any(|d| d.kind.label() == "File system"));
        assert!(list.iter().any(|d| !d.group.is_empty()), "some service has a load order group");
        let with_deps: Vec<_> = list.iter().filter(|d| !d.depends_on_text().is_empty()).collect();
        assert!(!with_deps.is_empty(), "some driver depends on a service or group");
        println!("{} drivers, {} with dependencies", list.len(), with_deps.len());
    }
}

/// The Windows words, as they read on Windows.
#[cfg(test)]
mod words_tests {
    use super::super::engine::{security_view, Reading, SecurityReading, Setting};
    use super::*;

    #[test]
    fn its_requirements_name_windows_update_powershell_pnputil_sc_and_admin_only_through_uac() {
        let r = requirements();
        assert_eq!((r.admin, r.network, r.programs), (true, true, &["PowerShell", "pnputil", "sc"][..]));
        let note = r.note.expect("a note under the requirements");
        for words in ["Windows Update service", "UAC", "install", "scan", "unload", "not start this app as administrator"] {
            assert!(note.contains(words), "the note says {words:?}: {note}");
        }
        assert_eq!(DESCRIPTION, "Installed drivers, their versions and available updates.", "as it was");
        assert_eq!(BUILTIN_TAB, "Windows built-in");
    }

    #[test]
    fn the_page_reads_as_it_did_on_windows() {
        let w = WORDS;
        assert_eq!((w.kernel_drivers_tile, w.kernel_third_party_tile), ("Registered with Windows", "Not shipped by Microsoft"));
        assert_eq!(w.kernel_reading, "Asking the service control manager for every driver registered on this machine.");
        assert_eq!(w.nothing_reported, "Windows published no driver registrations.");
        assert_eq!(w.store_nothing_reported, "Windows reported no third-party driver packages.");
        assert_eq!(w.store_inbox_note, "Inbox (Microsoft) package: not offered for removal.");
        assert_eq!(w.store_strip_note, "Read without administrator rights. Microsoft inbox packages are never offered for removal.");
        assert_eq!(w.shipped_with_system, Some("With Windows"));
        assert_eq!(w.update_column, "Windows Update");
        assert_eq!(w.restart_to_finish, "Restart Windows to finish installing drivers.");
        assert_eq!(w.admin_prompt, "Windows asks for administrator permission");
        assert_eq!(w.unload_asked, "Windows will be asked to stop \"{0}\".");
    }

    #[test]
    fn the_update_search_reads_as_it_did_on_windows() {
        use super::super::page::fill;
        let u = WORDS.updates;
        assert_eq!(u.check_on_open, "Check Windows Update when the page opens");
        assert_eq!(u.select_hint, "Select a driver to see its details and what Windows Update offers for it.");
        assert_eq!(u.all_up_to_date, "All drivers are up to date on Windows Update");
        assert_eq!(u.check_explained, "Checking compares every driver with Windows Update. It takes up to a minute and needs no administrator rights.");
        assert_eq!(u.searches, "Searches Windows Update");
        assert_eq!(fill(u.download_from, &["Acme", "12 March 2026", "3.1 MB"]), "From Acme, released 12 March 2026. 3.1 MB download from Windows Update.");
        assert_eq!(fill(u.also_offers, &["Alpha NIC", "1.0", "which is older"]), "Windows Update also offers Alpha NIC 1.0, which is older");
        assert_eq!(fill(u.older_offer, &["1.0"]), "Windows Update offers the older 1.0");
        assert_eq!(u.not_compared, "Not compared with Windows Update yet.");
        assert_eq!(u.newer_available, "A newer driver is on Windows Update");
        assert_eq!(fill(u.older_than_this, &["1.0"]), "Windows Update offers 1.0, which is older than this one.");
        assert_eq!(u.nothing_newer, "Nothing newer on Windows Update");
        assert_eq!(u.offered_column, "On Windows Update");
        assert_eq!(fill(u.maker_first, &["NVIDIA"]), "Graphics drivers usually reach NVIDIA's site before Windows Update.");
        assert_eq!(fill(u.maker_may, &["12 March 2020"]), "This driver is from 12 March 2020. Windows Update has nothing newer; the maker's site may.");
        assert_eq!(fill(u.older_confirm, &["Alpha", "1.0"]), "Windows Update offers Alpha (1.0).");
        assert_eq!(fill(u.install_confirm, &["2 driver updates"]), "Windows Update will download and install 2 driver updates.");
        assert_eq!(fill(u.details_line, &["Alpha 1.0", "1.0", "newer"]), "Windows Update offers: Alpha 1.0 (1.0, newer)");
        assert_eq!(fill(WORDS.unload_asked, &["acme"]), "Windows will be asked to stop \"acme\".");
    }

    #[test]
    fn the_engine_reads_as_it_did_on_windows() {
        let e = ENGINE;
        assert_eq!(e.searching, "Checking Windows Update for driver updates\u{2026}");
        assert_eq!(e.search_failed, "Could not check Windows Update");
        assert_eq!(e.confirm_prompt, "confirm the Windows prompt");
        assert_eq!(e.started_at_boot, "Not offered: Windows loaded it at boot, and the kernel refuses to stop a driver it started itself.");
        assert_eq!(e.unload_asks_rights, "Needs administrator rights (Windows will ask); most drivers refuse the request while the system runs.");
        assert_eq!(e.enable_consequence, "Windows starts the device again.");
        assert_eq!(e.rollback_consequence, "Windows goes back to the previous driver it kept for this device.");
        assert_eq!(e.system_restarts, "Windows restarts");
        assert_eq!(e.ships_with_system, "it ships with Windows");
    }

    #[test]
    fn the_requirements_list_the_new_needs_administrator_for_changes_and_the_network_for_virustotal() {
        let note = requirements().note.expect("a note");
        let (rights, internet) = note.split_once('\n').expect("the internet use of VirusTotal is on its own line");
        for words in ["remove driver packages", "back up drivers", "disable, enable, restart or roll back a device", "restore point"] {
            assert!(rights.contains(words), "administrator rights are asked to {words:?}: {rights}");
        }
        for words in ["lists", "problems", "signatures", "driver store", "security settings", "filter drivers", "normal rights only"] {
            assert!(rights.contains(words), "reads need normal rights, {words:?}: {rights}");
        }
        for words in ["VirusTotal", "off by default", "only a file's SHA-256"] {
            assert!(internet.contains(words), "the network line says {words:?}: {internet}");
        }
    }

    fn view(memory: Reading, blocklist: Reading) -> super::super::engine::SecurityView {
        security_view(Some(&SecurityReading { kernel_isolation: memory, signing_policy: blocklist }))
    }

    #[test]
    fn the_band_names_memory_integrity_and_the_blocklist_and_says_what_off_and_unreadable_mean() {
        let denied = || Reading::Failed("access is denied".into());
        assert_eq!(view(Reading::Value(1), Reading::Value(1)).items, [(MEMORY_INTEGRITY, Some(Setting::On)), (BLOCKLIST, Some(Setting::On))]);
        assert_eq!(view(Reading::Value(1), Reading::Value(0)).note, "The blocklist is off: Windows does not block known vulnerable drivers.");
        assert_eq!(view(super::super::windows_listing::memory_integrity_reading(None), Reading::Value(1)).note, "Memory integrity is off: Windows does not isolate the kernel from unsafe code.");
        assert_eq!(view(denied(), denied()).note, "Windows did not let us read these settings, so we do not guess.");
        assert_eq!(view(Reading::Value(1), denied()).note, "Windows did not let us read the vulnerable driver blocklist, so we do not guess.");
        assert_eq!(view(denied(), Reading::Value(0)).note, "Windows did not let us read Memory integrity, so we do not guess. The blocklist is off: Windows does not block known vulnerable drivers.");
        assert_eq!(SECURITY.link, Some(("Open Windows Security", "windowsdefender://coreisolation")));
        assert_eq!(SECURITY.read_only, "Read-only: change them in Windows Security.");
    }
}
