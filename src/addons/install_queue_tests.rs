//! The install queue shared by Installed Apps and Drivers (#111).

use super::drivers::Drivers;
use super::installed_apps::apps::App;
use super::installed_apps::InstalledApps;
use super::{until, Addon};
use crate::platform::install_queue::Work;
#[cfg(windows)]
use crate::addons::drivers::fake::Asked;
use crate::addons::drivers::fake::{FakeAdapter, Step};
use crate::platform::{AddonContext, Launch, RecordingRunner};
#[cfg(windows)]
use crate::test_ui::page_text;
use std::sync::{Arc, Mutex};

fn tool(key: &str) -> App {
    App { key: key.into(), name: key.into(), uninstall: format!("{key}.exe /S"), ..Default::default() }
}

/// An app winget can update ("Vendor.<key>" to 2.0): Windows only.
#[cfg(windows)]
fn newer(key: &str) -> App {
    App { winget_id: format!("Vendor.{key}"), available: "2.0".into(), ..tool(key) }
}

/// Drivers over a fake adapter, started on `ctx`, and the fake.
fn drivers_on(ctx: &AddonContext) -> (Drivers, Arc<FakeAdapter>) {
    let fake = Arc::new(FakeAdapter::default());
    let mut drivers = Drivers::with_adapter(fake.clone());
    drivers.start(ctx);
    (drivers, fake)
}

/// One sequence of the runner's launches and the fake adapter's
/// actions: the launches made so far each time a driver action started
/// or answered, in order.
fn sequence(fake: &FakeAdapter, runner: &Arc<RecordingRunner>) -> Arc<Mutex<Vec<(Step, Vec<Launch>)>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (into, runner) = (seen.clone(), runner.clone());
    fake.actions.witness(move |step, _| into.lock().unwrap().push((step, runner.launches())));
    seen
}

// Windows only: updates are winget's.
#[cfg(windows)]
#[test]
fn a_driver_install_launches_nothing_while_an_update_holds_the_install_queue() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let hub = addon.page().unwrap().apps.clone();
    hub.lock().apps = vec![newer("tool")];
    runner.hold();
    hub.update(vec!["tool".into()]);
    runner.wait_for(1);

    let (mut drivers, fake) = drivers_on(&ctx);
    let seen = sequence(&fake, &runner);
    let drv = drivers.page().unwrap().drv.clone();
    drv.install(vec!["update-1".into()]);
    until("Drivers says who holds the queue", || {
        drv.lock().busy.as_deref() == Some("Installed Apps is updating 1 item; this starts when it is done\u{2026}")
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(runner.launches().len(), 1, "only the update runs: {:?}", runner.launches());
    assert_eq!(fake.actions.asked(), [], "the driver install is not asked for yet");
    assert_eq!(ctx.install_queue().holder().map(|h| h.addon), Some("installed-apps"));
    assert_eq!(ctx.install_queue().waiting(), 1, "the driver update waits");

    runner.release();
    until("the driver install runs once the update ended", || !fake.actions.asked().is_empty());
    let asked = Asked::InstallUpdates { ids: vec!["update-1".into()], restore_point: false };
    assert_eq!(fake.actions.asked(), [asked]);
    until("the install ends", || !drivers.uninterruptible());
    let seen = seen.lock().unwrap().clone();
    let (step, before) = &seen[0];
    assert_eq!(*step, Step::Started);
    assert!(before.iter().any(|l| matches!(l, Launch::Run { program, args, .. } if program == "winget" && args[0] == "upgrade")), "the update ran before the driver install: {seen:?}");
}

#[test]
fn an_uninstall_waiting_for_the_queue_never_runs_once_turned_off() {
    let (ctx, runner) = AddonContext::recording();
    let (mut drivers, fake) = drivers_on(&ctx);
    fake.actions.hold();
    drivers.page().unwrap().drv.install_inf(r"C:\pkg\driver.inf".into());
    fake.actions.wait_for(1);

    let mut addon = InstalledApps::default();
    addon.start(&ctx);
    let hub = addon.page().unwrap().apps.clone();
    hub.lock().apps = vec![tool("first")];
    hub.uninstall(vec!["first".into()]);
    until("the uninstall says who holds the queue", || hub.lock().busy.as_deref() == Some("Drivers is installing 1 item; this starts when it is done\u{2026}"));
    assert_eq!(ctx.install_queue().waiting(), 1);

    addon.stop();
    fake.actions.release();
    until("the uninstall's job ended", || !addon.uninterruptible());
    until("the queue is free", || ctx.install_queue().holder().is_none());
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!runner.launches().iter().any(|l| matches!(l, Launch::StartAndWait { .. })), "no uninstaller ran: {:?}", runner.launches());
    until("the driver install ends", || !drivers.uninterruptible());
}

// Windows only: updates are winget's.
#[cfg(windows)]
#[test]
fn installed_apps_and_drivers_pages_show_who_holds_the_queue_while_they_wait() {
    let (ctx, runner) = AddonContext::recording();
    let mut apps = InstalledApps::default();
    apps.start(&ctx);
    let hub = apps.page().unwrap().apps.clone();
    hub.lock().apps = vec![newer("tool"), tool("other")];
    let (mut drivers, fake) = drivers_on(&ctx);
    let drv = drivers.page().unwrap().drv.clone();

    runner.hold();
    hub.update(vec!["tool".into()]);
    runner.wait_for(1);
    drv.install_inf(r"C:\pkg\driver.inf".into());
    until("the Drivers page says who holds the queue", || page_text(|ui, pc| drivers.ui(ui, pc)).contains("Installed Apps is updating 1 item; this starts when it is done\u{2026}"));
    assert_eq!(ctx.install_queue().waiting(), 1);
    runner.release();
    until("the update and the driver install end", || !apps.uninterruptible() && !drivers.uninterruptible());
    until("both pages are idle", || hub.lock().busy.is_none() && drv.lock().busy.is_none());
    hub.lock().apps = vec![tool("other")];

    fake.actions.hold();
    drv.install_inf(r"C:\pkg\driver.inf".into());
    fake.actions.wait_for(2);
    hub.uninstall(vec!["other".into()]);
    until("Installed Apps waits", || ctx.install_queue().waiting() == 1);
    until("the Installed Apps page says who holds the queue", || page_text(|ui, pc| apps.ui(ui, pc)).contains("Drivers is installing 1 item; this starts when it is done\u{2026}"));
    assert_eq!(ctx.install_queue().waiting(), 1);
    hub.stop_waiting();
    fake.actions.release();
    until("both end", || !apps.uninterruptible() && !drivers.uninterruptible());
}

#[test]
fn change_and_repair_wait_for_the_install_queue_and_say_what_they_do() {
    for (repair, verb) in [(false, "changing"), (true, "repairing")] {
        let (ctx, runner) = AddonContext::recording();
        let (mut drivers, fake) = drivers_on(&ctx);
        let seen = sequence(&fake, &runner);
        fake.actions.hold();
        drivers.page().unwrap().drv.install_inf(r"C:\pkg\driver.inf".into());
        fake.actions.wait_for(1);

        let mut addon = InstalledApps::default();
        addon.start(&ctx);
        let hub = addon.page().unwrap().apps.clone();
        hub.lock().apps = vec![App { modify: "tool-setup.exe /modify".into(), msi_code: "{TOOL}".into(), ..tool("tool") }];
        hub.modify("tool".into(), repair);
        until("it says who holds the queue", || hub.lock().busy.as_deref() == Some("Drivers is installing 1 item; this starts when it is done\u{2026}"));
        assert_eq!(ctx.install_queue().waiting(), 1);
        assert!(!runner.launches().iter().any(|l| matches!(l, Launch::StartAndWait { .. })), "no setup runs while Drivers installs");

        fake.actions.release();
        until("it ends", || !addon.uninterruptible() && !drivers.uninterruptible());
        let launches = runner.launches();
        assert!(launches.iter().any(|l| matches!(l, Launch::StartAndWait { .. })), "{repair}: the setup ran: {launches:?}");
        assert_eq!(fake.actions.asked().len(), 1, "{repair}: the driver install ran once");
        let seen = seen.lock().unwrap().clone();
        let (step, before) = seen.last().expect("the driver install answered");
        assert_eq!(*step, Step::Answered);
        assert!(!before.iter().any(|l| matches!(l, Launch::StartAndWait { .. })), "{repair}: the setup ran only after the driver install: {seen:?}");
        assert_eq!(ctx.install_queue().take_finished(), ["drivers", "installed-apps"], "{repair}: it held the queue");
        assert_eq!(ctx.install_queue().holder(), None);
        let holder = crate::platform::install_queue::Holder { addon: "installed-apps", name: "Installed Apps", work: if repair { Work::Repair } else { Work::Change }, items: 1 };
        assert_eq!(holder.text(), format!("Installed Apps is {verb} 1 item; this starts when it is done\u{2026}"));
    }
}
