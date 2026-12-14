//! Tests for `crate::addons::drivers`.

use super::*;
use crate::addons::until;
use crate::platform::Launch;

fn on(ctx: &AddonContext) -> Drivers {
    let mut addon = Drivers::default();
    addon.start(ctx);
    addon
}

fn hub(addon: &mut Drivers) -> Hub {
    addon.page().unwrap().drv.clone()
}

#[test]
fn turning_off_during_a_windows_update_install_keeps_its_page_to_follow_it_and_shows_nothing_of_it_later() {
    use action::{Outcome, Ran, UpdatesInstalled};
    let (ctx, runner) = AddonContext::recording();
    let fake = Arc::new(fake::FakeAdapter::default());
    let done = UpdatesInstalled { installed: vec!["update-1".into()], message: "Installed 1 driver update.".into(), error: false };
    fake.actions.answer_install_updates(Outcome::Ran(Ran { restore_note: None, restart: false, value: done }));
    let mut addon = Drivers::with_adapter(fake.clone());
    addon.start(&ctx);
    fake.actions.hold();
    hub(&mut addon).install(vec!["update-1".into()]);
    fake.actions.wait_for(1);
    assert!(addon.uninterruptible(), "a driver install is running");

    addon.stop();
    assert!(addon.uninterruptible(), "turning off does not cut the install short");
    let old = hub(&mut addon);
    assert!(old.lock().busy.as_deref().is_some_and(|b| b.starts_with("Installing")), "its page shows the running install");
    fake.actions.release();
    until("the install ends", || !addon.uninterruptible());
    let st = old.lock();
    assert!(st.busy.is_none(), "the install ended");
    assert_eq!(st.message, Some(("Installed 1 driver update.".to_string(), false)), "the page shows how the install ended");
    drop(st);
    assert_eq!(fake.actions.asked(), [fake::Asked::InstallUpdates { ids: vec!["update-1".into()], restore_point: false }], "nothing else is asked");
    assert!(runner.launches().is_empty(), "and nothing is launched");

    addon.start(&ctx);
    let st = hub(&mut addon).lock().message.clone();
    assert!(st.is_none(), "nothing of the old install is shown once on again");
}

#[test]
fn turning_off_during_a_package_install_or_a_device_action_waits_for_it_and_starts_nothing_more() {
    use engine::DeviceAction;
    type Job = Box<dyn Fn(&Hub)>;
    let jobs: Vec<(&str, Job)> = vec![
        ("package install", Box::new(|h| h.install_inf(r"C:\pkg\driver.inf".into()))),
        ("disable", Box::new(|h| h.device_action_with(DeviceAction::Disable, "PCI\\X".into(), false))),
        ("restart with a restore point", Box::new(|h| h.device_action_with(DeviceAction::Restart, "PCI\\X".into(), true))),
        ("rollback", Box::new(|h| h.device_action_with(DeviceAction::Rollback, "PCI\\X".into(), true))),
    ];
    for (name, start) in jobs {
        let (ctx, runner) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::default());
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.start(&ctx);
        fake.actions.hold();
        let h = hub(&mut addon);
        start(&h);
        fake.actions.wait_for(1);
        addon.stop();
        assert!(addon.uninterruptible(), "{name}: turning off does not cut the action short");
        h.scan();
        fake.actions.release();
        until("the action ends", || !addon.uninterruptible());
        assert_eq!(fake.actions.asked().len(), 1, "{name}: nothing else is asked once off");
        assert!(runner.launches().is_empty(), "{name}: the engine runs no program of its own");
    }
}

#[test]
fn turning_off_during_a_store_removal_or_backup_waits_for_it_and_asks_nothing_more() {
    use action::{Outcome, Ran};
    type Job = Box<dyn Fn(&Hub)>;
    let jobs: Vec<(&str, Job)> = vec![
        ("removal", Box::new(|h| h.remove_packages(vec!["oem1.inf".into()], false))),
        ("removal with a restore point", Box::new(|h| h.remove_packages(vec!["oem1.inf".into()], true))),
        ("forced removal", Box::new(|h| h.remove_forced("oem1.inf".into(), false))),
        ("backup", Box::new(|h| h.back_up(None, r"D:\B\Drivers".into()))),
    ];
    for (name, start) in jobs {
        let (ctx, runner) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::default());
        let runs = Ok(vec![store::PackageRun { name: "oem1.inf".into(), result: Ok(()) }]);
        fake.actions.answer_remove_packages(Outcome::Ran(Ran { restore_note: None, restart: false, value: runs.clone() }));
        fake.actions.answer_export_packages(Outcome::Ran(Ran { restore_note: None, restart: false, value: runs }));
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.start(&ctx);
        let h = hub(&mut addon);
        until("the first read ends", || {
            let st = h.lock();
            !st.listing && !st.store_reading
        });
        let package = |name: &str| store::StorePackage { published: name.into(), original: "a.inf".into(), provider: "Acme".into(), third_party: true, ..Default::default() };
        h.lock().store = vec![package("oem1.inf"), package("oem2.inf")].into();
        fake.actions.hold();
        start(&h);
        fake.actions.wait_for(1);
        addon.stop();
        assert!(addon.uninterruptible(), "{name}: turning off does not cut the job short");
        h.remove_packages(vec!["oem2.inf".into()], false);
        h.back_up(None, r"D:\B\Drivers".into());
        fake.actions.release();
        until("the job ends", || !addon.uninterruptible());
        assert!(h.lock().busy.is_none(), "{name}: the job ended");
        assert_eq!(fake.actions.asked().len(), 1, "{name}: nothing else is asked once off: {:?}", fake.actions.asked());
        assert!(runner.launches().is_empty(), "{name}: and nothing is launched");
    }
}

#[test]
fn turning_off_ends_a_slow_update_search_without_waiting_for_it() {
    let (ctx, runner) = AddonContext::recording();
    let fake = Arc::new(fake::FakeAdapter::default());
    let mut addon = Drivers::with_adapter(fake.clone());
    addon.start(&ctx);
    fake.actions.answer_search(action::Search::Found(vec![engine::DriverUpdate { id: "late".into(), ..Default::default() }]));
    fake.actions.hold_search();
    let old = hub(&mut addon);
    old.check_updates();
    until("the search is asked", || fake.actions.asked() == [fake::Asked::SearchUpdates]);
    assert!(!addon.uninterruptible(), "a search can be dropped");

    addon.stop();
    assert!(!addon.uninterruptible());
    assert!(addon.page().is_none(), "with nothing to wait for, the page goes at once");
    until("the search is ended without being let go", || fake.actions.searches_halted() == 1);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(old.lock().updates.is_none() && old.lock().message.is_none(), "its result is dropped");

    fake.actions.release_search();
    addon.start(&ctx);
    let fresh = hub(&mut addon);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let st = fresh.lock();
    assert!(st.updates.is_none() && st.message.is_none() && st.busy.is_none(), "nothing old once on again");
    assert_eq!(fake.actions.asked(), [fake::Asked::SearchUpdates], "nothing else is asked");
    assert!(runner.launches().is_empty(), "the engine runs no program of its own");
}

#[test]
fn scanning_and_unloading_are_dropped_at_once() {
    type Job = fn(&Hub);
    let jobs: [(&str, Job); 2] = [("scan", |h| h.scan()), ("unload", |h| h.unload("beep".into()))];
    for (name, start) in jobs {
        let (ctx, _) = AddonContext::recording();
        let fake = Arc::new(fake::FakeAdapter::default());
        let mut addon = Drivers::with_adapter(fake.clone());
        addon.start(&ctx);
        let h = hub(&mut addon);
        fake.actions.answer_scan_hardware(action::Outcome::Failed("late".into()));
        fake.actions.answer_unload(action::Outcome::Failed("late".into()));
        fake.actions.hold();
        start(&h);
        fake.actions.wait_for(1);
        addon.stop();
        assert!(!addon.uninterruptible(), "{name}: it does not hold the add-on on");
        assert!(addon.page().is_none(), "{name}: with nothing to wait for, the page goes at once");
        fake.actions.release();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(h.lock().message.is_none(), "{name}: the late outcome is dropped");
    }
}

#[test]
fn turned_off_it_asks_for_no_program() {
    let off = serde_json::json!({ "drivers": { "enabled": false, "settings": { "checkOnOpen": true, "summaryTile": true } } });
    let (mut host, runner) = crate::addons::AddonHost::for_tests(&off);
    assert!(!host.refresh("drivers"), "no page to refresh");
    assert!(runner.launches().is_empty(), "no PowerShell, pnputil nor sc while off");

    // A page's buttons still pressed after turning it off launch nothing.
    let (ctx, runner) = AddonContext::recording();
    let fake = Arc::new(fake::FakeAdapter::default());
    let mut addon = Drivers::with_adapter(fake.clone());
    addon.start(&ctx);
    let h = hub(&mut addon);
    addon.stop();
    h.check_updates();
    h.install(vec!["update-1".into()]);
    h.install_inf(r"C:\pkg\driver.inf".into());
    h.scan();
    h.unload("svc".into());
    h.refresh();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(runner.launches(), Vec::<Launch>::new(), "Check, install, INF install, scan and unload launch nothing");
    assert_eq!(fake.actions.asked(), [], "and ask the adapter for nothing");
    assert!(!h.lock().listing && h.lock().busy.is_none() && !addon.uninterruptible());
}

#[test]
fn the_platform_keeps_no_drivers_code() {
    let mut sources = vec![crate::test_sources::file("src/main.rs")];
    for module in ["src/app.rs", "src/page_settings.rs", "src/platform.rs"] {
        sources.extend(crate::test_sources::shipped(module));
    }
    for crate::test_sources::Source { path: file, text: src, .. } in &sources {
        for word in [concat!("drivers", "::"), concat!("page_", "drivers"), concat!("drv", "_ui"), concat!("self.", "drv")] {
            assert!(!src.contains(word), "{file} still has Drivers code ({word})");
        }
    }
}

/// The shipped code of a source file: before its tests, without comments.
fn shipped_code(src: &str) -> String {
    // A Windows checkout may have CRLF line endings.
    let src = src.replace("\r\n", "\n");
    let shipped = src.split(concat!("#[cfg(test)]\n", "mod tests")).next().unwrap_or(&src);
    shipped.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_shared_engine_runs_no_script_and_says_no_windows_word() {
    let engine: String = crate::test_sources::shipped("src/addons/drivers/engine.rs").iter().map(|s| shipped_code(&s.text)).collect::<Vec<_>>().join("\n");
    let words = [
        concat!("Power", "Shell"),
        concat!("power", "shell("),
        concat!("pnp", "util"),
        concat!("Win", "dows"),
        concat!("Micro", "soft"),
        concat!("U", "AC"),
        concat!("param([", "string]"),
        concat!("$", "Out"),
        concat!("ELEVATION_", "CANCELLED"),
    ];
    for word in words {
        assert!(!engine.contains(word), "the shared engine still has {word:?}");
    }
}

#[test]
fn the_add_on_asks_the_availability_module_about_neither_powershell_nor_the_device_setup_api() {
    // The add-on's shared code: drivers.rs itself (its platform adapters do
    // ask) and the shared modules with everything split out of them.
    let mut files = vec![crate::test_sources::file("src/addons/drivers.rs")];
    for module in ["engine", "page", "store", "action"] {
        files.extend(crate::test_sources::shipped(&format!("src/addons/drivers/{module}.rs")));
    }
    let sources: Vec<(String, String)> = files.into_iter().map(|s| (s.path, shipped_code(&s.text))).collect();
    for (file, src) in &sources {
        for word in [concat!("SystemFacility::", "PowerShell"), concat!("SystemFacility::", "DeviceSetupApi"), concat!("avail", "ability::")] {
            assert!(!src.contains(word), "{file} asks the availability module ({word})");
        }
    }
}

#[test]
fn the_store_and_filters_tabs_are_shown_exactly_where_the_adapter_declares_them() {
    use crate::availability::SystemFacility;
    let offered = SystemAdapter::OFFERED;
    assert_eq!(Scope::Store.shown(offered), FACILITIES.contains(&SystemFacility::DriverStore));
    assert_eq!(Scope::Filters.shown(offered), FACILITIES.contains(&SystemFacility::FilterDrivers));
}

#[test]
fn opening_device_manager_goes_through_the_context() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = on(&ctx);
    let page = addon.page().unwrap();
    page.open_device_manager();
    assert_eq!(runner.launches(), vec![Launch::Open("devmgmt.msc".into())]);
    assert_eq!(page.said.len(), 1, "the failure is told in the status bar");
}
