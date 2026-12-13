//! The Drivers page's tests (views, counts, signatures).

use super::*;

#[test]
fn sizes_follow_the_active_language() {
    let sizes = |code: &str| {
        crate::i18n::apply_choice(code);
        [fmt_size(512), fmt_size(5 * 1024 * 1024 + 512 * 1024)]
    };
    let (english, italian) = (sizes("en"), sizes("it"));
    crate::i18n::apply_choice("");
    assert_eq!(english, ["512 B", "5.5 MB"]);
    assert_eq!(italian, ["512 B", "5,5 MB"]);
}

#[test]
fn identical_entries_fold() {
    let a = DeviceDriver { name: "Apex 7".into(), version: "2.11.5.0".into(), provider: "SteelSeries".into(), present: true, ..Default::default() };
    let b = a.clone();
    let c = DeviceDriver { name: "Aerox 9".into(), ..a.clone() };
    let rows = fold(&[a, b, c], vec![0, 1, 2]);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].1, 2);
}

/// An adapter that has nothing: the tests fill the hub's lists by hand.
use crate::addons::drivers::fake::FakeAdapter;

pub(super) fn page_with(devices: Vec<DeviceDriver>, kernel: Vec<KernelDriver>) -> DriversPage {
    page_and_runner(devices, kernel).0
}

pub(super) fn page_and_runner(devices: Vec<DeviceDriver>, kernel: Vec<KernelDriver>) -> (DriversPage, Arc<crate::platform::RecordingRunner>) {
    let (page, runner, _) = page_runner_and_fake(devices, kernel);
    (page, runner)
}

/// The page over the adapter fake its actions are asked of.
pub(super) fn page_and_fake(devices: Vec<DeviceDriver>, kernel: Vec<KernelDriver>) -> (DriversPage, Arc<FakeAdapter>) {
    let (page, _, fake) = page_runner_and_fake(devices, kernel);
    (page, fake)
}

fn page_runner_and_fake(devices: Vec<DeviceDriver>, kernel: Vec<KernelDriver>) -> (DriversPage, Arc<crate::platform::RecordingRunner>, Arc<FakeAdapter>) {
    let (ctx, runner) = AddonContext::recording();
    let fake = Arc::new(FakeAdapter::default());
    let hub = Hub::new(ctx.clone(), fake.clone());
    {
        let mut st = hub.lock();
        st.devices = devices.into();
        st.kernel = kernel.into();
    }
    let mut page = DriversPage::new(hub, ctx);
    page.drv_ui.started = true;
    (page, runner, fake)
}

pub(super) fn gpu(name: &str) -> DeviceDriver {
    DeviceDriver {
        instance_id: name.into(),
        name: name.into(),
        class: "Display".into(),
        provider: "Acme".into(),
        third_party: true,
        version: "1.0.0.0".into(),
        date: "2025-01-01".into(),
        present: true,
        ..Default::default()
    }
}

/// Every text of one frame of the page, in drawing order.
fn frame(page: &mut DriversPage) -> Vec<String> {
    fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))), ..Default::default() };
    let mut out = Vec::new();
    // Two passes: the first one only sizes what the page lays out.
    for _ in 0..2 {
        out.clear();
        let output = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| page.ui(ui, &mut Vec::new()));
        });
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut out));
    }
    out
}

#[test]
fn the_page_speaks_italian_while_the_csv_export_stays_english() {
    let k = KernelDriver { service: "disk".into(), display: "Disk".into(), running: true, ..Default::default() };
    let mut page = page_with(vec![gpu("Alpha GPU")], vec![k.clone()]);
    crate::i18n::apply_choice("it");
    let hardware = frame(&mut page);
    page.drv_ui.scope = Scope::Kernel;
    let kernel = frame(&mut page);
    let csv = drivers_csv(&[DeviceDriver { started: true, ..gpu("Alpha GPU") }], &[k], None, &SignatureBook::default(), true);
    crate::i18n::apply_choice("");
    for italian in ["Driver hardware", "Moduli del kernel", "Schede video", "Produttore", "Versione", "Mostra non connessi", "Sicurezza"] {
        // The tabs carry their count ("Driver hardware  1").
        assert!(hardware.iter().any(|t| t.starts_with(italian)), "{italian:?} in {hardware:?}");
    }
    for italian in ["Stato", "Avvio", "Fornitore", "Firma", "In esecuzione", "Memoria del kernel"] {
        assert!(kernel.iter().any(|t| t == italian), "{italian:?} in {kernel:?}");
    }
    assert!(csv.starts_with("Kind,Name,"), "{csv}");
    assert!(csv.contains(",Running,") && csv.contains(",Working,"), "the export stays English: {csv}");
}

#[test]
fn counts_and_groups_are_worked_out_once_per_change_of_data_or_filter() {
    let mut page = page_with(vec![gpu("Alpha GPU"), gpu("Beta GPU")], vec![KernelDriver { service: "disk".into(), display: "Disk".into(), ..Default::default() }]);
    for _ in 0..5 {
        frame(&mut page);
    }
    assert_eq!(page.derived_builds(), 1, "five frames, nothing changed");

    page.drv_ui.search = "alpha".into();
    let shown = frame(&mut page);
    frame(&mut page);
    assert_eq!(page.derived_builds(), 2, "the filter changed once");
    assert!(shown.iter().any(|t| t == "Alpha GPU") && !shown.iter().any(|t| t == "Beta GPU"));

    page.drv.lock().devices = vec![gpu("Alpha GPU"), gpu("Beta GPU"), gpu("Gamma GPU")].into();
    frame(&mut page);
    frame(&mut page);
    assert_eq!(page.derived_builds(), 3, "a new read of the devices");

    page.drv_ui.scope = Scope::Kernel;
    frame(&mut page);
    frame(&mut page);
    assert_eq!(page.derived_builds(), 4, "another scope");
    page.drv_ui.kernel_filter = KernelScope::Loaded;
    frame(&mut page);
    frame(&mut page);
    assert_eq!(page.derived_builds(), 5, "the kernel scope changed");
}

fn loaded(service: &str, vendor: &str, path: &str, size: Option<u64>) -> KernelDriver {
    // As the Windows adapter reads it.
    let third_party = crate::addons::drivers::windows_listing::third_party_on_windows(vendor);
    KernelDriver { service: service.into(), display: service.into(), vendor: vendor.into(), third_party, running: true, path: path.into(), image_size: size, ..Default::default() }
}

fn tile_values(page: &mut DriversPage) -> Vec<String> {
    let t = frame(page);
    let at = t.iter().position(|x| x == "Drivers").expect("the tiles are shown");
    // Each tile draws its label, value and subtitle in turn.
    (0..4).map(|i| t[at + i * 3 + 1].clone()).collect()
}

#[test]
fn figures_follow_the_text_filter_and_not_the_scope() {
    let kernel = vec![
        loaded("nvlddmkm", "NVIDIA", "nv.sys", Some(2048)),
        loaded("disk", "Microsoft", "disk.sys", Some(1024)),
        KernelDriver { service: "vbox".into(), display: "vbox".into(), vendor: "Oracle".into(), third_party: true, ..Default::default() },
    ];
    let mut page = page_with(Vec::new(), kernel);
    page.drv_ui.scope = Scope::Kernel;
    assert_eq!(tile_values(&mut page), ["3", "2", "2", "3.0 KB"]);
    page.drv_ui.search = "nvlddmkm".into();
    assert_eq!(tile_values(&mut page), ["1", "1", "1", "2.0 KB"]);
    // Another scope changes the rows, not the figures.
    page.drv_ui.kernel_filter = KernelScope::NotLoaded;
    assert_eq!(tile_values(&mut page), ["1", "1", "1", "2.0 KB"]);
}

#[test]
fn an_unreadable_module_list_says_an_unknown_amount_and_a_note() {
    let mut row = loaded("disk", "Microsoft", "disk.sys", None);
    row.modules_unread = true;
    let mut page = page_with(Vec::new(), vec![row]);
    page.drv_ui.scope = Scope::Kernel;
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "an unknown amount"), "{t:?}");
    assert!(t.iter().any(|x| x == crate::i18n::t(KERNEL_MEMORY_NOTE)));
}

#[test]
fn the_page_shares_the_lists_instead_of_copying_them() {
    let mut page = page_with(vec![gpu("Alpha GPU")], Vec::new());
    frame(&mut page);
    let st = page.drv.lock();
    let view = page.derived.as_ref().unwrap();
    assert!(Arc::ptr_eq(&view.devices, &st.devices), "the page holds the hub's snapshot");
}

#[test]
fn rows_come_out_grouped_sorted_and_folded_as_before() {
    let mut devices = vec![gpu("beta GPU"), gpu("Alpha GPU"), gpu("beta GPU")];
    devices.push(DeviceDriver { class: "Net".into(), ..gpu("Zeta NIC") });
    let mut page = page_with(devices, Vec::new());
    let shown = frame(&mut page);
    let at = |what: &str| shown.iter().position(|t| t == what).unwrap_or_else(|| panic!("{what} is shown: {shown:?}"));
    assert!(at("Display") < at("Alpha GPU") && at("Alpha GPU") < at("beta GPU") && at("beta GPU") < at("Network") && at("Network") < at("Zeta NIC"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "2 entries folded into one"));
    assert_eq!(shown.iter().filter(|t| *t == "beta GPU").count(), 1, "identical entries are one row");
}

#[test]
fn only_the_rows_in_view_are_built_and_the_selection_stays() {
    let devices: Vec<DeviceDriver> = (0..3000).map(|i| gpu(&format!("Driver {i:04}"))).collect();
    let mut page = page_with(devices, Vec::new());
    page.drv_ui.selected_device = Some("Driver 0002".into());
    let shown = frame(&mut page);
    assert!(shown.iter().any(|t| t == "Driver 0000"), "the first rows are built");
    assert!(!shown.iter().any(|t| t == "Driver 2999"), "the last row is not");
    let rows = shown.iter().filter(|t| t.starts_with("Driver 0") || t.starts_with("Driver 1") || t.starts_with("Driver 2")).count();
    assert!(rows < 100, "{rows} rows built for a screen of rows");
    // A label of the side panel's own (its buttons may sit below the fold, where it scrolls).
    assert!(shown.iter().any(|t| t == "Released"), "the side panel shows the selected driver");
}

#[test]
fn the_filter_tab_says_why_it_has_no_rows() {
    let list = |names: &[&str]| FilterRead::Filters(names.iter().map(|n| FilterDriver { name: n.to_string(), altitude: "1".into(), instances: 1, frame: 0 }).collect());
    assert_eq!(filter_note(None, 0, false).unwrap().0, "Reading the filters\u{2026}");
    assert_eq!(filter_note(Some(&FilterRead::NeedsAdmin), 0, false), Some(("Needs administrator rights to list filters.".to_string(), None)));
    assert_eq!(filter_note(Some(&FilterRead::Failed("boom".into())), 0, false), Some(("Filters could not be listed".to_string(), Some("boom".to_string()))));
    assert_eq!(filter_note(Some(&list(&[])), 0, false).unwrap().0, "No filters are loaded.");
    assert_eq!(filter_note(Some(&list(&["a"])), 0, true).unwrap().0, "No filter matches what you typed.");
    assert_eq!(filter_note(Some(&list(&["a"])), 1, true), None);
}

#[test]
fn the_filter_search_matches_names_in_any_case() {
    let f = |n: &str| FilterDriver { name: n.into(), altitude: "1".into(), instances: 1, frame: 0 };
    let all = [f("WdFilter"), f("bindflt"), f("FileCrypt")];
    assert_eq!(filter_rows(&all, "").len(), 3);
    assert_eq!(filter_rows(&all, "wdf").iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["WdFilter"]);
    assert_eq!(filters_count(&FilterRead::NeedsAdmin), 0);
}

#[test]
fn the_other_tabs_still_draw_without_the_filter_tab_in_the_way() {
    let mut page = page_with(vec![gpu("Alpha GPU")], vec![loaded("disk", "Microsoft", "disk.sys", Some(1024))]);
    assert!(frame(&mut page).iter().any(|t| t == "Alpha GPU"));
    page.drv_ui.scope = Scope::Kernel;
    assert!(frame(&mut page).iter().any(|t| t == "disk"));
}

#[test]
fn kinds_group_audio_together() {
    assert_eq!(crate::i18n::t(kind_of("MEDIA")), "Sound");
    assert_eq!(crate::i18n::t(kind_of("AudioProcessingObject")), "Sound");
    assert_eq!(crate::i18n::t(kind_of("HIDClass")), "Mice, keyboards and controllers");
}

// ---------------------------------------------------- signatures (#25)

fn book(entries: &[(&str, Signature)]) -> Arc<SignatureBook> {
    let mut b = SignatureBook::default();
    for (path, sig) in entries {
        b.insert(path, sig.clone());
    }
    Arc::new(b)
}

fn whql() -> Signature {
    Signature::Whql { signer: crate::addons::drivers::signature::WHQL_PUBLISHER.into() }
}

fn kernel_page(signatures: Arc<SignatureBook>) -> DriversPage {
    let kernel = vec![
        loaded("nvlddmkm", "NVIDIA", r"C:\d\nv.sys", Some(2048)),
        loaded("cpuz", "CPUID", r"C:\d\cpuz.sys", Some(1024)),
        loaded("mycomp", "", r"C:\d\mycomp.sys", None),
        loaded("fresh", "Acme", r"C:\d\fresh.sys", None),
    ];
    let mut page = page_with(Vec::new(), kernel);
    page.drv.lock().signatures = signatures;
    page.drv_ui.scope = Scope::Kernel;
    page
}

fn sample_book() -> Arc<SignatureBook> {
    book(&[
        (r"C:\d\nv.sys", whql()),
        (r"C:\d\cpuz.sys", Signature::Unsigned),
        (r"C:\d\mycomp.sys", Signature::CouldNotCheck("the catalog database is busy".into())),
    ])
}

#[test]
fn kernel_modules_have_a_signature_column_with_every_value() {
    let mut page = kernel_page(sample_book());
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "Signature"), "the column header: {t:?}");
    for value in ["WHQL", "Unsigned", "Not checked"] {
        assert!(t.iter().any(|x| x == value), "{value} is shown: {t:?}");
    }
    // A long result is cut to the column's width.
    assert!(t.iter().any(|x| x.starts_with("Could not check")), "{t:?}");
}

#[test]
fn the_unsigned_scope_has_its_count_and_lists_only_unsigned_modules() {
    let mut page = kernel_page(sample_book());
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "Unsigned  1"), "the scope button counts the unsigned ones: {t:?}");
    assert!(t.iter().any(|x| x == "All  4"));
    page.drv_ui.kernel_filter = KernelScope::Unsigned;
    let t = frame(&mut page);
    assert!(t.iter().any(|x| x == "cpuz"), "{t:?}");
    for hidden in ["nvlddmkm", "mycomp", "fresh"] {
        assert!(!t.iter().any(|x| x == hidden), "{hidden} is not unsigned: {t:?}");
    }
    assert!(t.iter().any(|x| x == "1 shown"));
}

#[test]
fn a_signature_that_arrives_later_updates_the_count_once_and_the_rest_is_not_redone() {
    let mut page = kernel_page(Arc::new(SignatureBook::default()));
    for _ in 0..3 {
        frame(&mut page);
    }
    assert_eq!(page.derived_builds(), 1, "three frames, nothing changed");
    assert!(frame(&mut page).iter().any(|x| x == "Unsigned  0"));
    page.drv.lock().signatures = sample_book();
    let t = frame(&mut page);
    frame(&mut page);
    assert_eq!(page.derived_builds(), 2, "the new results are worked out once, in the same derived data");
    assert!(t.iter().any(|x| x == "Unsigned  1"), "{t:?}");
}

#[test]
fn both_detail_panels_show_a_signature_row_and_the_signer() {
    let mut page = kernel_page(sample_book());
    page.drv_ui.selected_kernel = Some("nvlddmkm".into());
    let t = frame(&mut page);
    let at = t.iter().position(|x| x == "Signer").unwrap_or_else(|| panic!("a Signer row: {t:?}"));
    assert_eq!(t[at + 1], crate::addons::drivers::signature::WHQL_PUBLISHER);
    assert!(t.iter().filter(|x| *x == "Signature").count() >= 2, "the header and the panel's row: {t:?}");

    let device = DeviceDriver { inf: "camo.inf".into(), provider: "Reincubate".into(), ..gpu("Camo") };
    let mut page = page_with(vec![device.clone()], Vec::new());
    page.drv.lock().signatures = book(&[(&device.inf_path(), Signature::Signed { signer: "Reincubate Ltd".into() })]);
    page.drv_ui.selected_device = Some("Camo".into());
    let t = frame(&mut page);
    let at = t.iter().position(|x| x == "Signature").unwrap_or_else(|| panic!("a Signature row: {t:?}"));
    assert_eq!(t[at + 1], "Signed");
    assert_eq!(t[at + 2], "Signer");
    assert_eq!(t[at + 3], "Reincubate Ltd");
}

#[test]
fn a_driver_not_checked_yet_says_so_and_has_no_signer_row() {
    let rows = kernel_detail_rows(&KernelDriver::default(), true, None, true);
    assert!(rows.contains(&("Signature", "Not checked".to_string())));
    assert!(!rows.iter().any(|(k, _)| *k == "Signer"));
    let failed = Signature::CouldNotCheck("in use".into());
    assert!(kernel_details(&KernelDriver::default(), true, Some(&failed), true).contains("Signature: Could not check: in use\n"));
    let d = DeviceDriver { name: "Camo".into(), ..Default::default() };
    assert!(device_details(&d, None, None).contains("Signature: Not checked\n"));
    assert!(device_details(&d, None, Some(&whql())).contains(&format!("Signer: {}\n", crate::addons::drivers::signature::WHQL_PUBLISHER)));
}

#[test]
fn the_csv_fills_the_signature_column_for_kernel_modules_only() {
    let k = |service: &str, path: &str| KernelDriver { service: service.into(), path: path.into(), ..Default::default() };
    let signatures = book(&[(r"C:\d\a.sys", whql()), (r"C:\d\b.sys", Signature::CouldNotCheck("busy, try later".into()))]);
    let device = DeviceDriver { name: "Dev".into(), ..Default::default() };
    let csv = drivers_csv(&[device], &[k("a", r"C:\d\a.sys"), k("b", r"C:\d\b.sys"), k("c", r"C:\d\c.sys")], None, &signatures, true);
    let lines: Vec<&str> = csv.lines().collect();
    assert!(lines[0].ends_with(",Depends on,Signature,Problem code,Problem"));
    assert!(lines[1].ends_with(",,,,,,,,"), "a device row without a driver file leaves it empty: {}", lines[1]);
    assert!(lines[2].ends_with(",WHQL,,"), "{}", lines[2]);
    assert!(lines[3].ends_with(",\"Could not check: busy, try later\",,"), "a cell with a comma is quoted: {}", lines[3]);
    assert!(lines[4].ends_with(",Not checked,,"), "{}", lines[4]);
}
