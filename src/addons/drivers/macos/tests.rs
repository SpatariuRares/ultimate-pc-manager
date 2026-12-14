//! Tests for `crate::addons::drivers::macos`.

use super::*;
use crate::i18n::t as tr;
use crate::platform::{Launch, RecordingRunner, When};

#[test]
fn its_requirements_name_the_macos_tools_and_no_windows_one() {
    let r = requirements();
    assert_eq!((r.admin, r.network, r.programs), (false, true, &["system_profiler", "kmutil", "systemextensionsctl", "csrutil", "spctl"][..]));
    let note = r.note.expect("a note under the requirements");
    for words in ["normal rights only", "kernel extensions", "system extensions", "SIP", "Gatekeeper", "VirusTotal"] {
        assert!(note.contains(words), "the note says {words:?}: {note}");
    }
    for windows in ["PowerShell", "pnputil", "UAC", "Windows"] {
        assert!(!note.contains(windows), "no {windows:?} on a Mac: {note}");
    }
    assert_eq!(DESCRIPTION, "Devices, kernel and system extensions, their versions and signatures.", "no updates on a Mac");
    assert_eq!(tr(DESCRIPTION_KEY), DESCRIPTION, "the catalog says it");
    assert_eq!(tr(WORDS.builtin_tab), "Built into the Mac");
}

#[test]
fn the_kernel_tiles_say_from_apple_or_not_and_no_page_word_names_windows() {
    assert_eq!((tr(WORDS.kernel_drivers_tile), tr(WORDS.kernel_third_party_tile)), ("Kernel and system extensions", "Not from Apple"));
    assert_eq!(WORDS.shipped_with_system, None, "a Mac's own drivers keep their date");
    let w = WORDS;
    let u = w.updates;
    let update_words = [u.check_on_open, u.select_hint, u.all_up_to_date, u.check_explained, u.searches, u.download_from, u.also_offers, u.older_offer, u.not_compared, u.newer_available, u.older_than_this, u.nothing_newer, u.offered_column, u.maker_first, u.maker_may, u.older_confirm, u.details_line].map(tr);
    let page_words = [w.kernel_drivers_tile, w.kernel_third_party_tile, w.kernel_reading, w.nothing_reported, w.store_nothing_reported, w.store_inbox_note, w.store_strip_note, w.update_column, w.restart_to_finish, w.admin_prompt, w.unload_asked].map(tr);
    let counted = [w.ready_headline, w.install_confirm, w.installing].map(|key| crate::i18n::tn(key, 2, &[]));
    for text in page_words.into_iter().chain(update_words).chain(counted.iter().map(String::as_str)) {
        for windows in ["Windows", "Microsoft", "service control manager"] {
            assert!(!text.contains(windows), "no {windows:?} on a Mac: {text}");
        }
    }
}

#[test]
fn the_engine_words_name_no_windows_facility() {
    let e = ENGINE;
    for text in [e.searching, e.search_failed, e.confirm_prompt, e.started_at_boot, e.unload_asks_rights, e.enable_consequence, e.rollback_consequence, e.system_restarts, e.ships_with_system].map(tr) {
        for windows in ["Windows", "Microsoft", "UAC", "PowerShell"] {
            assert!(!text.contains(windows), "no {windows:?} on a Mac: {text}");
        }
    }
}

#[test]
fn the_band_names_sip_and_gatekeeper_and_says_what_off_means() {
    use super::super::engine::{security_view, Reading, Setting};
    let view = |sip: Reading, gatekeeper: Reading| security_view(Some(&SecurityReading { kernel_isolation: sip, signing_policy: gatekeeper }));
    let v = view(Reading::Value(1), Reading::Value(1));
    assert_eq!(v.items, [("System Integrity Protection", Some(Setting::On)), ("Gatekeeper", Some(Setting::On))]);
    assert_eq!(v.note, "");
    assert_eq!(
        view(Reading::Value(0), Reading::Value(0)).note,
        "System Integrity Protection is off: macOS does not protect its own files and kernel from changes. \
Gatekeeper is off: apps from anywhere open without a check."
    );
    let v = view(Reading::Failed("x".into()), Reading::Value(1));
    assert_eq!(v.items[0].1, Some(Setting::Unreadable), "an unreadable value is not guessed");
    assert_eq!(v.note, "macOS did not tell us whether System Integrity Protection is on, so we do not guess.");
    assert_eq!(SECURITY.link.map(|(text, link)| (tr(text), link)), Some(("Open Privacy & Security", "x-apple.systempreferences:com.apple.preference.security")));
    assert_eq!(tr(SECURITY.read_only), "Read-only: change them in System Settings (SIP only from macOS Recovery).");
}

/// `kmutil showloaded --list-only --no-kernel-components` on a MacBook
/// Air M4 (macOS 26), a few of its lines, plus one third-party kext.
const KMUTIL: &str = "No variant specified, falling back to release
   10   22 0xfffffe0007ccb560 0x1e9b0    0x1e9b0    com.apple.kec.corecrypto (26.0) 6F8A08D8-BAF9-3914-A73B-C93A72D692DB <9 8 7 6 5 3>
  207    3 0xfffffe0007c67010 0x56841    0x56841    com.apple.filesystems.apfs (2811.160.7) 3DF839AD-4FB4-3196-A7C0-A9BC8B3FC1E5 <47 22 19 18 10 9 8 7 6 5 4 3>
  216    0 0xfffffe0007436880 0x895      0x895      com.apple.driver.AppleFileSystemDriver (3.0.1) 8F56FD3D-EFBF-38C5-A726-548585EC8D04 <22 6 5>
  270    0 0xfffffe0007d30000 0x2a000    0x2a000    com.highpoint-tech.kext.HighPointRR (4.22.1) 0B1C2D3E-0000-1111-2222-333344445555 <9 8 7 6 5 3>
";

/// `systemextensionsctl list` on the same Mac.
const SYSEXT: &str = "4 extension(s)
--- com.apple.system_extension.cmio (Go to 'System Settings > General > Login Items & Extensions > Camera Extensions' to modify these system extension(s))
enabled\tactive\tteamID\tbundleID (version)\tname\t[state]
\t*\t2MMRE5MTB8\tcom.obsproject.obs-studio.mac-camera-extension (32.0.4/20197751539)\tOBS Virtual Camera\t[activated waiting for user]
--- com.apple.system_extension.endpoint_security (Go to 'System Settings > General > Login Items & Extensions > Endpoint Security Extensions' to modify these system extension(s))
enabled\tactive\tteamID\tbundleID (version)\tname\t[state]
\t\tW5W395V82Y\tcom.nordvpn.macos.Shield (10.15.1/383)\tNordVPN protection\t[terminated waiting to uninstall on reboot]
*\t*\tW5W395V82Y\tcom.nordvpn.macos.Shield (10.16.0/384)\tNordVPN protection\t[activated enabled]
";

/// `system_profiler -json SPUSBHostDataType SPThunderboltDataType
/// SPPCIDataType` on the same Mac (the two buses and the Thunderbolt
/// peer are captured; the keyboard under the first bus is added with
/// the reporter's own keys).
const PROFILE: &str = r#"{
  "SPPCIDataType" : [ ],
  "SPThunderboltDataType" : [
    {
      "_items" : [
        {
          "_name" : "Windows USB4(TM) Connection Manager",
          "device_id_key" : "0x83F",
          "device_name_key" : "Windows USB4(TM) Connection Manager",
          "vendor_id_key" : "0x045E",
          "vendor_name_key" : "Microsoft Corporation"
        }
      ],
      "_name" : "thunderboltusb4_bus_1",
      "device_name_key" : "MacBook Air",
      "route_string_key" : "0",
      "switch_uid_key" : "0x05ACFFDF7FE439D1",
      "vendor_name_key" : "Apple Inc."
    }
  ],
  "SPUSBHostDataType" : [
    {
      "_items" : [
        {
          "_name" : "Magic Keyboard",
          "USBDeviceKeyProductID" : "0x029C",
          "USBDeviceKeyProductVersion" : "2.07",
          "USBDeviceKeyVendorID" : "0x05AC",
          "USBDeviceKeyVendorName" : "Apple Inc.",
          "USBKeyLocationID" : "0x00100000"
        }
      ],
      "_name" : "USB 3.1 Bus",
      "Driver" : "AppleT8132USBXHCI",
      "USBKeyHardwareType" : "Built-in",
      "USBKeyLocationID" : "0x00000000"
    }
  ]
}"#;

#[test]
fn loaded_kernel_extensions_have_their_bundle_id_version_size_and_maker() {
    let rows = parse_kexts(KMUTIL);
    let ids: Vec<&str> = rows.iter().map(|r| r.service.as_str()).collect();
    assert_eq!(ids, ["com.apple.kec.corecrypto", "com.apple.filesystems.apfs", "com.apple.driver.AppleFileSystemDriver", "com.highpoint-tech.kext.HighPointRR"]);
    let apfs = &rows[1];
    assert_eq!((apfs.version.as_str(), apfs.image_size, apfs.load_index), ("2811.160.7", Some(0x56841), Some(207)));
    assert_eq!(apfs.kind, KernelKind::FileSystem, "a file system extension");
    assert_eq!(rows[2].kind, KernelKind::Kernel, "a driver named after file systems is not one");
    assert!(rows.iter().all(|r| r.is_loaded() && crate::i18n::t(r.state_label()) == "Running"));
    assert_eq!(apfs.vendor, "Apple", "Apple's own shows its maker");
    assert!(!apfs.third_party(), "Apple's own is built in");
    assert!(rows[3].vendor.is_empty(), "a third-party maker is named by its signature, not guessed");
    assert!(rows[3].third_party(), "another maker's kernel extension is third party");
}

#[test]
fn system_extensions_have_their_team_version_category_and_state() {
    let rows = parse_system_extensions(SYSEXT);
    assert_eq!(rows.len(), 3);
    let obs = &rows[0];
    assert_eq!((obs.service.as_str(), obs.display.as_str()), ("com.obsproject.obs-studio.mac-camera-extension", "OBS Virtual Camera"));
    assert_eq!((obs.version.as_str(), obs.vendor.as_str()), ("32.0.4/20197751539", "2MMRE5MTB8"));
    assert_eq!(obs.group, "Camera · activated waiting for user");
    assert!(!obs.is_loaded(), "active but not enabled");
    assert!(obs.third_party());
    let (old, new) = (&rows[1], &rows[2]);
    assert_eq!(old.group, "Endpoint Security · terminated waiting to uninstall on reboot");
    assert!(!old.is_loaded() && new.is_loaded());
    assert_eq!(new.version, "10.16.0/384");
}

#[test]
fn devices_come_from_the_usb_thunderbolt_and_pci_buses_nested_ones_included() {
    let rows = parse_devices(PROFILE).unwrap();
    let names: Vec<(&str, &str)> = rows.iter().map(|d| (d.class.as_str(), d.name.as_str())).collect();
    assert_eq!(names, [("USB", "USB 3.1 Bus"), ("USB", "Magic Keyboard"), ("Thunderbolt", "thunderboltusb4_bus_1"), ("Thunderbolt", "Windows USB4(TM) Connection Manager")]);
    let bus = &rows[0];
    assert_eq!((bus.manufacturer.as_str(), bus.provider.as_str(), bus.service.as_str()), ("Apple", "Apple", "AppleT8132USBXHCI"));
    assert!(!bus.third_party(), "the Mac's own bus is built in");
    let keyboard = &rows[1];
    assert_eq!((keyboard.version.as_str(), keyboard.hardware_ids.as_slice()), ("2.07", &["USB\\VID_0x05AC&PID_0x029C".to_string()][..]));
    assert_eq!(keyboard.instance_id, "USB\\0x00100000");
    assert_eq!(keyboard.provider, "Apple Inc.", "Apple's own keyboard shows its maker");
    assert!(!keyboard.third_party(), "Apple's own keyboard is built in");
    assert!(!rows[2].third_party(), "the Mac's own Thunderbolt bus");
    assert_eq!((rows[3].provider.as_str(), rows[3].version.as_str()), ("Microsoft Corporation", ""), "another maker's device keeps its maker");
    assert!(rows[3].third_party(), "another maker's device is third party, Microsoft's included");
    assert!(rows.iter().all(|d| d.present && d.started && d.status() == "Working"));
    assert!(parse_devices("not json").is_err(), "an unreadable profile is an error, not an empty list");
}

fn command_lines(runner: &RecordingRunner) -> Vec<String> {
    runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, .. } => format!("{program} {}", args.join(" ")),
            other => panic!("only programs run: {other:?}"),
        })
        .collect()
}

fn no_folders() -> Folders {
    Folders { kexts: Vec::new(), system: None }
}

#[test]
fn the_lists_are_read_through_the_process_runner_with_these_command_lines() {
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("SPUSBHostDataType".into()), 0, PROFILE);
    runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
    runner.prepare(When::Arg("list".into()), 0, SYSEXT);
    assert_eq!(read_devices(&runner).unwrap().len(), 4);
    assert_eq!(read_kernel(&runner, &no_folders()).unwrap().len(), 7, "kernel then system extensions");
    assert_eq!(
        command_lines(&runner),
        [
            "system_profiler -json SPUSBHostDataType SPThunderboltDataType SPPCIDataType",
            "kmutil showloaded --list-only --no-kernel-components",
            "systemextensionsctl list"
        ]
    );
}

#[test]
fn one_extension_tool_failing_keeps_the_other_list_and_both_failing_is_an_error() {
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("list".into()), 0, SYSEXT);
    assert_eq!(read_kernel(&runner, &no_folders()).unwrap().len(), 3);
    let runner = RecordingRunner::default();
    assert!(read_kernel(&runner, &no_folders()).unwrap_err().contains("kmutil"));
    assert!(read_devices(&runner).unwrap_err().contains("system_profiler"));
}

#[test]
fn the_security_band_reads_sip_and_gatekeeper() {
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("status".into()), 0, "System Integrity Protection status: enabled.\n");
    runner.prepare(When::Arg("--status".into()), 1, "assessments disabled\n");
    let r = read_security(&runner);
    assert_eq!((r.kernel_isolation, r.signing_policy), (Reading::Value(1), Reading::Value(0)));
    assert_eq!(command_lines(&runner), ["csrutil status", "spctl --status"]);
    let r = read_security(&RecordingRunner::default());
    assert!(matches!(r.kernel_isolation, Reading::Failed(_)) && matches!(r.signing_policy, Reading::Failed(_)), "never guessed");
}

#[test]
fn each_extension_gets_the_path_of_its_bundle_for_the_signature_check() {
    let root = std::env::temp_dir().join(format!("upcm-drivers-{}", std::process::id()));
    let plist = |id: &str, short: &str, build: &str| {
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>bin</string><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleShortVersionString</key><string>{short}</string><key>CFBundleVersion</key><string>{build}</string></dict></plist>"#)
    };
    let write = |dir: PathBuf, text: String| {
        std::fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
        std::fs::write(dir.join("Contents/Info.plist"), text).unwrap();
        std::fs::write(dir.join("Contents/MacOS/bin"), "").unwrap();
    };
    write(root.join("Extensions/HighPointRR.kext"), plist("com.highpoint-tech.kext.HighPointRR", "4.22.1", "1"));
    write(root.join("SystemExtensions/AAAA/com.nordvpn.macos.Shield.systemextension"), plist("com.nordvpn.macos.Shield", "10.15.1", "383"));
    write(root.join("SystemExtensions/BBBB/com.nordvpn.macos.Shield.systemextension"), plist("com.nordvpn.macos.Shield", "10.16.0", "384"));
    // Apple's stub bundle: no executable, so no path (its code is in the kernel collection).
    let stub = root.join("Extensions/apfs.kext/Contents");
    std::fs::create_dir_all(&stub).unwrap();
    std::fs::write(stub.join("Info.plist"), plist("com.apple.filesystems.apfs", "2811.160.7", "1")).unwrap();
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
    runner.prepare(When::Arg("list".into()), 0, SYSEXT);
    let rows = read_kernel(&runner, &Folders { kexts: vec![root.join("Extensions")], system: Some(root.join("SystemExtensions")) }).unwrap();
    let path = |id: &str, version: &str| rows.iter().find(|r| r.service == id && r.version == version).unwrap().path.clone();
    assert_eq!(path("com.highpoint-tech.kext.HighPointRR", "4.22.1"), root.join("Extensions/HighPointRR.kext").to_string_lossy());
    assert_eq!(path("com.nordvpn.macos.Shield", "10.16.0/384"), root.join("SystemExtensions/BBBB/com.nordvpn.macos.Shield.systemextension").to_string_lossy());
    assert_eq!(path("com.nordvpn.macos.Shield", "10.15.1/383"), root.join("SystemExtensions/AAAA/com.nordvpn.macos.Shield.systemextension").to_string_lossy());
    assert_eq!(path("com.apple.filesystems.apfs", "2811.160.7"), "", "a stub bundle without its code: no path");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_bundle_without_a_version_is_not_taken_for_the_loaded_extension() {
    let root = std::env::temp_dir().join(format!("upcm-drivers-noversion-{}", std::process::id()));
    let dir = root.join("Extensions/HighPointRR.kext");
    std::fs::create_dir_all(dir.join("Contents/MacOS")).unwrap();
    std::fs::write(
        dir.join("Contents/Info.plist"),
        r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>bin</string><key>CFBundleIdentifier</key><string>com.highpoint-tech.kext.HighPointRR</string></dict></plist>"#,
    )
    .unwrap();
    std::fs::write(dir.join("Contents/MacOS/bin"), "").unwrap();
    let runner = RecordingRunner::default();
    runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
    let rows = read_kernel(&runner, &Folders { kexts: vec![root.join("Extensions")], system: None }).unwrap();
    let _ = std::fs::remove_dir_all(&root);
    let row = rows.iter().find(|r| r.service == "com.highpoint-tech.kext.HighPointRR").unwrap();
    assert_eq!(row.path, "", "the bundle on disk may be another version than the loaded one");
}

#[test]
fn the_adapter_runs_its_tools_through_the_add_on_contexts_runner() {
    let (ctx, runner) = crate::platform::AddonContext::recording();
    runner.prepare(When::Arg("SPUSBHostDataType".into()), 0, PROFILE);
    runner.prepare(When::Arg("showloaded".into()), 0, KMUTIL);
    runner.prepare(When::Arg("list".into()), 0, SYSEXT);
    runner.prepare(When::Arg("status".into()), 0, "System Integrity Protection status: enabled.\n");
    runner.prepare(When::Arg("--status".into()), 0, "assessments enabled\n");
    let adapter = SystemAdapter::from_context(&ctx);
    assert_eq!(adapter.devices().unwrap().len(), 4);
    assert!(adapter.kernel().unwrap().len() >= 7, "kernel then system extensions");
    let s = adapter.security();
    assert_eq!((s.kernel_isolation, s.signing_policy), (Reading::Value(1), Reading::Value(1)));
    assert_eq!(
        command_lines(&runner),
        [
            "system_profiler -json SPUSBHostDataType SPThunderboltDataType SPPCIDataType",
            "kmutil showloaded --list-only --no-kernel-components",
            "systemextensionsctl list",
            "csrutil status",
            "spctl --status"
        ]
    );
}

#[test]
fn the_store_and_the_filters_are_unavailable_on_a_mac() {
    let (ctx, runner) = crate::platform::AddonContext::recording();
    let adapter = SystemAdapter::from_context(&ctx);
    assert_eq!(adapter.store().unwrap_err(), unavailable_error(SystemFacility::DriverStore));
    assert!(matches!(adapter.filters(), FilterRead::Failed(e) if e == unavailable_error(SystemFacility::FilterDrivers)));
    assert!(runner.launches().is_empty(), "nothing is run for them");
}

#[test]
fn every_driver_action_is_unsupported_on_a_mac_and_nothing_is_run() {
    let (ctx, runner) = crate::platform::AddonContext::recording();
    crate::addons::drivers::action::assert_every_action_unsupported(&SystemAdapter::from_context(&ctx));
    assert!(runner.launches().is_empty(), "nothing is run for them");
}

#[test]
fn real_mac_lists_loaded_apple_kernel_extensions_devices_and_security() {
    let real = SystemAdapter { runner: Arc::new(crate::platform::SystemRunner) };
    let kernel = real.kernel().expect("the extension tools run with normal rights");
    assert!(kernel.iter().any(|k| k.service.starts_with("com.apple.") && k.is_loaded()), "{kernel:?}");
    real.devices().expect("the hardware profile is readable");
    let s = real.security();
    assert!(matches!(s.kernel_isolation, Reading::Value(_)), "csrutil status is readable: {s:?}");
}
