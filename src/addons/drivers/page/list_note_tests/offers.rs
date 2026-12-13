//! Tests of the tab hints and texts and of what the page offers on each system.

use super::*;

#[test]
fn each_tab_shows_its_own_filter_hint() {
    let (mut page, mut screen) = (page_with(vec![gpu("Alpha GPU")], vec![module(r"C:\x\acme.sys")]), Screen::new());
    let shown = |t: &[(Pos2, String)], s: &str| t.iter().any(|(_, x)| x == s);
    let devices = screen.settle(&mut page);
    assert!(shown(&devices, "Find a driver or maker"), "Device drivers hint unchanged");
    assert!(!shown(&devices, "Driver name, service or vendor"));
    page.drv_ui.scope = Scope::Kernel;
    let kernel = screen.settle(&mut page);
    assert!(shown(&kernel, "Driver name, service or vendor"));
    assert!(!shown(&kernel, "Find a driver or maker"));
}

#[test]
fn each_tab_shows_its_own_empty_panel_text() {
    let (mut page, mut screen) = (page_with(vec![gpu("Alpha GPU")], vec![module(r"C:\x\acme.sys")]), Screen::new());
    let shown = |t: &[(Pos2, String)], s: &str| t.iter().any(|(_, x)| x == s);
    let drivers = crate::i18n::t(WORDS.updates.select_hint);
    let kernel_text = "Select a kernel module to see where it lives, how much memory it holds and whether it can be unloaded.";
    let devices = screen.settle(&mut page);
    assert!(shown(&devices, drivers) && !shown(&devices, kernel_text));
    page.drv_ui.scope = Scope::Kernel;
    let kernel = screen.settle(&mut page);
    assert!(shown(&kernel, kernel_text) && !shown(&kernel, drivers));
}

#[test]
fn offering_nothing_the_device_list_menu_and_panel_offer_no_action() {
    let mut page = page_offering(Offered::NONE, vec![device("Magic Keyboard", "USB")], vec![]);
    let mut screen = Screen::new();
    page.drv_ui.selected_device = Some(r"ROOT\Magic Keyboard\0000".into());
    let shown = device_menu(&mut screen, &mut page, "Magic Keyboard");
    assert!(drawn(&shown, "Copy details") && drawn(&shown, "Class"), "{shown:?}");
    let offered: Vec<&String> = shown.iter().map(|(_, t)| t).filter(|t| action_only(t)).collect();
    assert!(offered.is_empty(), "{offered:?}");
    let menu = more_actions(&mut screen, &mut page);
    assert!(drawn(&menu, "Export the list as CSV\u{2026}"), "{menu:?}");
    let offered: Vec<&String> = menu.iter().map(|(_, t)| t).filter(|t| action_only(t)).collect();
    assert!(offered.is_empty(), "no package install, scan nor back up: {offered:?}");
}

#[test]
fn offering_nothing_the_kernel_menu_has_no_device_manager_nor_unload() {
    let mut page = page_offering(Offered::NONE, vec![], vec![module("/Library/Extensions/Acme.kext")]);
    let mut screen = Screen::new();
    page.drv_ui.selected_kernel = Some("acme".into());
    let (_, items) = opened_menu(&mut screen, &mut page);
    let labels: Vec<&str> = items.iter().map(|(_, t)| t.as_str()).collect();
    assert_eq!(labels, ["Open file location", "Copy details", "Advanced", "Copy service name", "Copy SHA-256"]);
    let all = screen.settle(&mut page);
    let offered: Vec<&String> = all.iter().map(|(_, t)| t).filter(|t| action_only(t)).collect();
    assert!(offered.is_empty(), "the side panel too: {offered:?}");
}

#[test]
fn opening_the_device_manager_follows_its_own_offer_not_the_device_actions() {
    let only = |offered: Offered| {
        let mut page = page_offering(offered, vec![device("Alpha NIC", "Net")], vec![module(r"C:\Windows\System32\drivers\acme.sys")]);
        let mut screen = Screen::new();
        page.drv_ui.selected_device = Some(r"ROOT\Alpha NIC\0000".into());
        let mut shown = device_menu(&mut screen, &mut page, "Alpha NIC");
        let mut screen = Screen::new();
        page.drv_ui.selected_kernel = Some("acme".into());
        let (row, items) = opened_menu(&mut screen, &mut page);
        shown.extend(items.into_iter().map(|(y, t)| (Pos2::new(row.x, y), t)));
        shown.extend(screen.settle(&mut page));
        shown
    };
    let manager = only(Offered { device_manager: true, ..Offered::NONE });
    assert!(drawn(&manager, "Open in Device Manager") && drawn(&manager, "Open Device Manager"), "{manager:?}");
    assert!(!drawn(&manager, "Disable device") && !drawn(&manager, "Restart device"), "{manager:?}");
    let actions = only(Offered { device_actions: true, ..Offered::NONE });
    assert!(drawn(&actions, "Disable device") && drawn(&actions, "Restart device"), "{actions:?}");
    assert!(!actions.iter().any(|(_, t)| t.contains("Device Manager")), "{actions:?}");
}

#[test]
fn offering_nothing_the_problems_line_still_shows_without_the_update_band() {
    let broken = DeviceDriver { problem: 28, ..device("Broken NIC", "Net") };
    let mut page = page_offering(Offered::NONE, vec![broken], vec![]);
    let shown = Screen::new().settle(&mut page);
    assert!(drawn(&shown, &problems::band_text(1)) && drawn(&shown, "Show them"), "{shown:?}");
    assert!(!shown.iter().any(|(_, t)| t.contains("checked for updates") || t.contains("Check for updates")), "{shown:?}");
}

#[test]
fn offering_every_family_the_page_shows_every_action_and_tab() {
    let mut page = page_offering(Offered::ALL, vec![device("Alpha NIC", "Net")], vec![]);
    let mut screen = Screen::new();
    let shown = screen.settle(&mut page);
    for want in ["Check for updates", crate::i18n::t(BACKUP_ALL_LABEL), crate::i18n::t(WORDS.update_column)] {
        assert!(drawn(&shown, want), "{want:?}: {shown:?}");
    }
    for tab in ["Driver store", "Filter drivers"] {
        assert!(shown.iter().any(|(_, t)| t.starts_with(tab)), "{tab}: {shown:?}");
    }
    let menu = more_actions(&mut screen, &mut page);
    assert!(drawn(&menu, "Install from an INF file\u{2026}") && drawn(&menu, "Scan for hardware changes"), "{menu:?}");
    let mut screen = Screen::new();
    let shown = device_menu(&mut screen, &mut page, "Alpha NIC");
    for want in ["Open the driver's folder", "Disable device", "Restart device", "Roll back driver"] {
        assert!(drawn(&shown, want), "{want:?}: {shown:?}");
    }
}

#[test]
fn each_family_shows_only_its_own_entries() {
    let only = |offered: Offered| {
        let mut page = page_offering(offered, vec![device("Alpha NIC", "Net")], vec![]);
        let mut screen = Screen::new();
        let mut shown = screen.settle(&mut page);
        shown.extend(more_actions(&mut screen, &mut page));
        shown
    };
    let scan = only(Offered { scan_hardware: true, ..Offered::NONE });
    assert!(drawn(&scan, "Scan for hardware changes") && !drawn(&scan, "Install from an INF file\u{2026}") && !drawn(&scan, crate::i18n::t(BACKUP_ALL_LABEL)), "{scan:?}");
    let package = only(Offered { install_package: true, ..Offered::NONE });
    assert!(drawn(&package, "Install from an INF file\u{2026}") && !drawn(&package, "Scan for hardware changes"), "{package:?}");
    let back_up = only(Offered { back_up_packages: true, ..Offered::NONE });
    assert!(drawn(&back_up, crate::i18n::t(BACKUP_ALL_LABEL)) && !drawn(&back_up, "Check for updates"), "{back_up:?}");
    let search = only(Offered { search_updates: true, ..Offered::NONE });
    assert!(drawn(&search, "Check for updates") && drawn(&search, crate::i18n::t(WORDS.update_column)) && !drawn(&search, "Class"), "{search:?}");
}

#[test]
fn the_store_and_filter_tabs_show_only_when_the_adapter_reads_them_and_a_saved_hidden_one_falls_back() {
    let tabs = |shown: &[(Pos2, String)]| ["Driver store", "Filter drivers"].map(|tab| shown.iter().any(|(_, t)| t.starts_with(tab)));
    let mut page = page_offering(Offered::NONE, vec![device("Magic Keyboard", "USB")], vec![]);
    page.drv_ui.scope = Scope::Store;
    let shown = Screen::new().settle(&mut page);
    assert!(page.drv_ui.scope == Scope::Hardware, "a saved hidden tab opens the first one");
    assert_eq!(tabs(&shown), [false, false], "{shown:?}");
    assert!(shown.iter().any(|(_, t)| t.starts_with("Kernel modules")));

    let shown = Screen::new().settle(&mut page_offering(Offered { reads_store: true, ..Offered::NONE }, vec![], vec![]));
    assert_eq!(tabs(&shown), [true, false], "{shown:?}");
    let shown = Screen::new().settle(&mut page_offering(Offered { reads_filters: true, ..Offered::NONE }, vec![], vec![]));
    assert_eq!(tabs(&shown), [false, true], "{shown:?}");
}

#[test]
fn opening_the_page_searches_for_updates_only_when_the_family_is_offered() {
    for (offered, searches) in [(Offered::ALL, 1), (Offered { search_updates: false, ..Offered::ALL }, 0)] {
        let (ctx, _) = AddonContext::recording();
        let fake = Arc::new(FakeAdapter::offering(offered));
        let mut page = DriversPage::new(Hub::new(ctx.clone(), fake.clone()), ctx);
        page.check_on_open = true;
        page.opened();
        if searches > 0 {
            fake.actions.wait_for(searches);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let searched = fake.actions.asked().iter().filter(|a| **a == crate::addons::drivers::fake::Asked::SearchUpdates).count();
        assert_eq!(searched, searches, "{offered:?}");
    }
}

#[test]
fn the_csv_has_the_update_column_only_when_the_update_search_is_offered() {
    let d = DeviceDriver { name: "Dev".into(), instance_id: "PCI-X".into(), ..Default::default() };
    let with = drivers_csv(&[d.clone()], &[], None, &SignatureBook::default(), true);
    let without = drivers_csv(&[d], &[], None, &SignatureBook::default(), false);
    assert!(with.lines().next().unwrap().contains(&format!(",INF/Service,{},Instance ID/Path,", crate::i18n::t(WORDS.update_column))), "{with}");
    assert!(without.lines().next().unwrap().contains(",INF/Service,Instance ID/Path,"), "{without}");
    assert!(!without.contains(crate::i18n::t(WORDS.update_column)) && !without.contains("not checked"), "{without}");
    let (header, row) = (without.lines().next().unwrap(), without.lines().nth(1).unwrap());
    assert_eq!(header.split(',').count(), row.split(',').count(), "every row keeps the header's columns: {without}");
}
