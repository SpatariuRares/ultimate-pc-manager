//! Tests of the kernel scopes and figures.

use super::*;

fn sample() -> Vec<KernelDriver> {
    let k = |service: &str, running: bool, vendor: &str, kind: KernelKind, size: Option<u64>| KernelDriver {
        service: service.into(),
        running,
        // As the Windows adapter reads them.
        third_party: crate::addons::drivers::windows_listing::third_party_on_windows(vendor),
        vendor: vendor.into(),
        kind,
        image_size: size,
        ..Default::default()
    };
    vec![
        k("ntfs", true, "Microsoft Corporation", KernelKind::FileSystem, Some(3_000_000)),
        k("disk", true, "Microsoft Corporation", KernelKind::Kernel, Some(100_000)),
        k("nvlddmkm", true, "NVIDIA Corporation", KernelKind::Kernel, Some(40_000_000)),
        k("vbox", false, "Oracle Corporation", KernelKind::Kernel, None),
        k("fastfat", false, "Microsoft Corporation", KernelKind::FileSystem, None),
        k("beep", false, "", KernelKind::Kernel, None),
    ]
}

fn services(scope: KernelScope, list: &[KernelDriver]) -> Vec<&str> {
    list.iter().filter(|d| scope.matches(d, None)).map(|d| d.service.as_str()).collect()
}

#[test]
fn scopes_filter_the_list() {
    let list = sample();
    assert_eq!(services(KernelScope::All, &list).len(), 6);
    assert_eq!(services(KernelScope::Loaded, &list), ["ntfs", "disk", "nvlddmkm"]);
    assert_eq!(services(KernelScope::NotLoaded, &list), ["vbox", "fastfat", "beep"]);
    assert_eq!(services(KernelScope::ThirdParty, &list), ["nvlddmkm", "vbox"]);
    assert_eq!(services(KernelScope::FileSystem, &list), ["ntfs", "fastfat"]);
}

#[test]
fn scopes_keep_a_fixed_order_and_labels() {
    let labels: Vec<&str> = KernelScope::ALL.iter().map(|s| s.label()).collect();
    assert_eq!(labels, ["All", "Loaded", "Not loaded", "Third-party", "File system"]);
    assert_eq!(KernelScope::default(), KernelScope::All);
}

#[test]
fn scope_counts_match_the_sample() {
    let list = sample();
    let counts: Vec<usize> = KernelScope::ALL.iter().map(|s| s.count(&list, &SignatureBook::default())).collect();
    assert_eq!(counts, [6, 3, 3, 2, 2]);
}

#[test]
fn four_figures_of_the_sample() {
    let f = KernelFigures::of(&sample());
    assert_eq!(f, KernelFigures { drivers: 6, loaded: 3, third_party: 2, memory: Some(43_100_000) });
}

#[test]
fn kernel_memory_counts_only_loaded_images() {
    let mut list = sample();
    list[3].image_size = Some(9_999);
    assert_eq!(KernelFigures::of(&list).memory, Some(43_100_000));
}

fn on_disk(service: &str, path: &str, size: u64) -> KernelDriver {
    KernelDriver { service: service.into(), running: true, path: path.into(), image_size: Some(size), ..Default::default() }
}

#[test]
fn a_service_in_a_pending_state_counts_as_loaded() {
    for code in [2, 3, 4, 5, 6, 7] {
        let d = KernelDriver { running: code == 4, state_code: Some(code), ..Default::default() };
        assert!(KernelScope::Loaded.matches(&d, None), "state {code}");
        assert!(!KernelScope::NotLoaded.matches(&d, None), "state {code}");
    }
    let stopped = KernelDriver { state_code: Some(1), ..Default::default() };
    assert!(KernelScope::NotLoaded.matches(&stopped, None) && !KernelScope::Loaded.matches(&stopped, None));
}

#[test]
fn two_services_on_one_file_add_its_size_once() {
    let rows = [on_disk("a", r"C:\Windows\System32\drivers\x.sys", 500), on_disk("b", r"c:\windows\system32\DRIVERS\X.SYS", 500), on_disk("c", r"C:\y.sys", 7)];
    assert_eq!(KernelFigures::of(&rows).memory, Some(507));
}

#[test]
fn an_unreadable_module_list_makes_memory_unknown_not_zero() {
    let mut rows = [on_disk("a", r"C:\x.sys", 0)];
    rows[0].image_size = None;
    rows[0].modules_unread = true;
    let f = KernelFigures::of(&rows);
    assert_eq!(f.memory, None);
    assert_eq!(f.loaded, 1);
}

#[test]
fn four_figures_of_an_empty_list() {
    assert_eq!(KernelFigures::of(&[]), KernelFigures { memory: Some(0), ..Default::default() });
}

#[test]
fn a_saved_index_picks_the_scope_and_an_unknown_one_falls_back_to_all() {
    let read = |v: serde_json::Value| serde_json::from_value::<KernelScope>(v).unwrap();
    assert_eq!(read(serde_json::json!(3)), KernelScope::ThirdParty);
    assert_eq!(read(serde_json::json!(4)), KernelScope::FileSystem);
    assert_eq!(read(serde_json::json!(9)), KernelScope::All);
    assert_eq!(read(serde_json::json!("everything")), KernelScope::All);
}

#[test]
fn a_scope_is_saved_and_read_by_its_command_line_name() {
    let names: Vec<serde_json::Value> = KernelScope::ALL.iter().map(|s| serde_json::to_value(s).unwrap()).collect();
    assert_eq!(names, ["all", "loaded", "not-loaded", "third-party", "file-system"]);
    for scope in KernelScope::ALL {
        assert_eq!(serde_json::from_value::<KernelScope>(serde_json::to_value(scope).unwrap()).unwrap(), scope);
    }
    assert_eq!(KernelScope::parse("Not-Loaded"), Some(KernelScope::NotLoaded), "case does not matter");
    assert_eq!(KernelScope::parse("kernel"), None);
}

#[test]
fn the_file_system_scope_follows_the_service_type_not_its_label() {
    let fs = KernelDriver { kind: KernelKind::FileSystem, ..Default::default() };
    assert!(KernelScope::FileSystem.matches(&fs, None));
    assert_eq!(KernelKind::FileSystem.label(), "File system");
    assert!(!KernelScope::FileSystem.matches(&KernelDriver::default(), None), "a plain kernel driver");
}

#[test]
fn the_unsigned_scope_lists_only_modules_whose_check_found_no_signature() {
    let mut list = sample();
    let mut book = SignatureBook::default();
    for d in list.iter_mut() {
        d.path = format!(r"C:\drivers\{}.sys", d.service);
    }
    book.insert(r"C:\drivers\nvlddmkm.sys", Signature::Whql { signer: "x".into() });
    book.insert(r"C:\DRIVERS\vbox.sys", Signature::Unsigned);
    book.insert(r"C:\drivers\beep.sys", Signature::CouldNotCheck("busy".into()));
    // ntfs, disk and fastfat were not checked yet.
    let unsigned: Vec<&str> = list.iter().filter(|d| KernelScope::Unsigned.matches(d, book.of(&d.path))).map(|d| d.service.as_str()).collect();
    assert_eq!(unsigned, ["vbox"], "not checked and could not check are not unsigned");
    assert_eq!(KernelScope::Unsigned.count(&list, &book), 1);
    assert_eq!(KernelScope::SHOWN.map(|s| s.label()), ["All", "Loaded", "Not loaded", "Third-party", "File system", "Unsigned"]);
    assert_eq!(KernelScope::Unsigned.count(&list, &SignatureBook::default()), 0, "nothing is unsigned before a check says so");
    assert_eq!(KernelScope::parse("Unsigned"), Some(KernelScope::Unsigned));
    assert_eq!(serde_json::to_value(KernelScope::Unsigned).unwrap(), "unsigned");
    assert_eq!(serde_json::from_value::<KernelScope>(serde_json::json!("unsigned")).unwrap(), KernelScope::Unsigned, "it is saved by its name");
    assert_eq!(KernelScope::from_index(4), KernelScope::FileSystem, "saved indexes keep their meaning");
}
