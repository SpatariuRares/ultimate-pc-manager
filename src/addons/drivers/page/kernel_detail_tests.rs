//! Tests of the kernel module details and the CSV export.

use super::*;

#[test]
fn csv_export_carries_kernel_columns_and_neutralises_text() {
    let k = KernelDriver {
        service: "=svc".into(), display: "@Disk".into(), vendor: "-Acme".into(), running: true, start_type: "Boot",
        load_index: Some(7), image_size: Some(4096), group: "+Base".into(),
        depends_services: vec!["Tcpip".into()], depends_groups: vec!["NDIS".into()], ..Default::default()
    };
    let csv = drivers_csv(&[], &[k], None, &SignatureBook::default(), true);
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    assert_eq!(&header[10..], ["Start type", "Load index", "Kernel memory (bytes)", "Load order group", "Depends on", "Signature", "Problem code", "Problem"]);
    assert_eq!(header.iter().filter(|h| h.contains("kind")).count(), 0, "the kind is the Class/Type column");
    let row = lines.next().unwrap();
    assert!(row.contains(",'@Disk,") && row.contains(",'-Acme,") && row.contains(",'=svc,"));
    assert!(row.ends_with(",Boot,7,4096,'+Base,Tcpip; group NDIS,Not checked,,"), "{row}");
    assert!(row.contains(",Kernel,"), "the kind sits in Class/Type: {row}");
}

#[test]
fn csv_export_device_rows_keep_their_columns() {
    let d = DeviceDriver { name: "=Evil".into(), instance_id: "PCI-X".into(), ..Default::default() };
    let csv = drivers_csv(&[d], &[], None, &SignatureBook::default(), true);
    let row = csv.lines().nth(1).unwrap();
    assert!(row.starts_with("Device,'=Evil,"), "{row}");
    assert!(row.ends_with(",not checked,PCI-X,,,,,,,,"), "{row}");
}

#[test]
fn csv_export_device_rows_carry_their_signature_and_problem() {
    let d = DeviceDriver { name: "Cam".into(), instance_id: "USB-1".into(), inf: "oem9.inf".into(), present: true, problem: 28, ..Default::default() };
    let signed = Signature::Signed { signer: "=Reincubate".into() };
    let mut book = SignatureBook::default();
    book.insert(&d.inf_path(), signed.clone());
    let row = drivers_csv(&[d.clone()], &[], None, &book, true).lines().nth(1).unwrap().to_string();
    let explanation = problems::explain(28).explanation;
    assert!(row.ends_with(&format!(",{},28,{}", csv_text_field(&signature_text(Some(&signed))), csv_text_field(crate::i18n::t(explanation)))), "{row}");
    let none = DeviceDriver { problem: 0, inf: String::new(), ..d };
    let row = drivers_csv(&[none], &[], None, &SignatureBook::default(), true).lines().nth(1).unwrap().to_string();
    assert!(row.ends_with(",,,"), "no signature, no problem: {row}");
}

#[test]
fn csv_export_says_the_same_state_as_the_page() {
    for (running, code, label) in [(true, None, "Running"), (false, None, "Stopped"), (false, Some(3), "Stop pending"), (true, Some(2), "Start pending")] {
        let k = KernelDriver { running, state_code: code, ..Default::default() };
        let csv = drivers_csv(&[], &[k.clone()], None, &SignatureBook::default(), true);
        assert_eq!(crate::i18n::t(k.state_label()), label);
        assert!(csv.lines().nth(1).unwrap().contains(&format!(",{label},")), "{label}: {csv}");
    }
}

fn sample() -> KernelDriver {
    KernelDriver {
        service: "acpiex".into(),
        display: "Microsoft ACPIEx Driver".into(),
        running: true,
        start_type: "Boot",
        start_code: Some(0),
        kind: drivers::KernelKind::Kernel,
        path: r"C:\Windows\System32\Drivers\acpiex.sys".into(),
        version: "10.0.26100.1".into(),
        vendor: "Microsoft Corporation".into(),
        group: "Boot Bus Extender".into(),
        image_size: Some(155_648),
        load_index: Some(7),
        ..Default::default()
    }
}

#[test]
fn copy_details_uses_fixed_labels_in_order() {
    let expected = "Driver: Microsoft ACPIEx Driver\n\
Service name: acpiex\n\
State: Running\n\
Kind: Kernel\n\
Start type: Boot\n\
Version: 10.0.26100.1\n\
Vendor: Microsoft Corporation\n\
Signature: Not checked\n\
Load index: 7 (Boot Bus Extender)\n\
Load order group: Boot Bus Extender\n\
Kernel memory: 152.0 KB\n\
Location: C:\\Windows\\System32\\Drivers\\acpiex.sys\n\
Unload: ";
    assert_eq!(kernel_details(&sample(), true, None, true), format!("{expected}{}\n", crate::i18n::t(drivers::words().started_at_boot)));
}

#[test]
fn missing_values_show_a_dash() {
    let d = KernelDriver { running: false, version: String::new(), vendor: String::new(), group: String::new(), image_size: None, load_index: None, ..sample() };
    let text = kernel_details(&d, false, None, true);
    assert!(text.contains("State: Stopped\n"));
    assert!(text.contains("Version: \u{2014}\n"));
    assert!(text.contains("Vendor: \u{2014}\n"));
    assert!(text.contains("Load index: \u{2014}\n"));
    assert!(text.contains("Kernel memory: \u{2014}\n"));
    assert!(text.contains("Unload: Not loaded.\n"));
}

#[test]
fn group_and_dependencies_rows_appear_only_when_present_and_in_order() {
    let d = KernelDriver { depends_services: vec!["Tcpip".into()], depends_groups: vec!["NDIS".into()], ..sample() };
    let text = kernel_details(&d, true, None, true);
    assert!(text.contains("Load index: 7 (Boot Bus Extender)\nLoad order group: Boot Bus Extender\nDepends on: Tcpip, NDIS (group)\nKernel memory: "), "{text}");
    let bare = kernel_details(&KernelDriver { group: String::new(), ..sample() }, true, None, true);
    assert!(!bare.contains("Load order group") && !bare.contains("Depends on"), "{bare}");
    assert!(kernel_details(&sample(), true, None, true).contains("Load order group: Boot Bus Extender\n"));
    assert!(!kernel_details(&sample(), true, None, true).contains("Depends on"));
}

#[test]
fn the_modules_using_a_kernel_module_show_only_when_it_has_some() {
    let d = KernelDriver { used_by: vec!["nvidia_drm".into(), "nvidia_uvm".into()], ..sample() };
    let text = kernel_details(&d, true, None, true);
    assert!(text.contains("Load order group: Boot Bus Extender\nUsed by: nvidia_drm, nvidia_uvm\nKernel memory: "), "{text}");
    assert!(!kernel_details(&sample(), true, None, true).contains("Used by"));
}

#[test]
fn pending_states_show_in_the_state_row() {
    let d = KernelDriver { running: false, state_code: Some(6), ..sample() };
    assert!(kernel_details(&d, true, None, true).contains("State: Pause pending\n"));
}

#[test]
fn load_index_without_group_has_no_parentheses() {
    let d = KernelDriver { group: String::new(), ..sample() };
    assert!(kernel_details(&d, true, None, true).contains("Load index: 7\n"));
}

#[test]
fn empty_filter_uses_the_kernel_no_match_text() {
    assert_eq!(crate::i18n::t(KERNEL_NO_MATCH), "No driver name, display name or vendor matches the filter.");
}
