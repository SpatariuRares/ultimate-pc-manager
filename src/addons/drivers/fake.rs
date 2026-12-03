//! The tests' Drivers adapter fake: [`FakeActions`] records every action
//! asked for, with its arguments, and answers the outcome a test set
//! ("unsupported" until one is set) and offers every action family, the
//! driver store and the filter drivers until a test sets what it offers (so
//! a page test sees today's Windows page); [`FakeAdapter`] lists the
//! drivers a test gave it (none by default) and acts through a
//! [`FakeActions`]. A test fake with reads of its own gets the action
//! methods from [`fake_actions!`]. [`FakeActions::hold`] keeps every
//! action running (after it was recorded) until [`FakeActions::release`],
//! so a test can act while one runs; [`FakeActions::witness`] lets a test
//! note what else happened when an action started and answered.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard};

use super::action::{Offered, Outcome, PackageRuns, Search, Told, UpdatesInstalled};
use super::engine::{DeviceAction, DeviceDriver, KernelDriver, SecurityReading};
use super::filters::FilterRead;
use super::signature::Signature;
use super::store::StorePackage;

/// One action the adapter was asked for, with its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    SearchUpdates,
    InstallUpdates { ids: Vec<String>, restore_point: bool },
    InstallPackage { path: String, restore_point: bool },
    RemovePackages { names: Vec<String>, force: bool, restore_point: bool },
    ExportPackages { names: Vec<String>, folder: String },
    DeviceAction { action: DeviceAction, instance_id: String, restore_point: bool },
    ScanHardware,
    Unload { service: String },
}

/// When [`FakeActions::witness`] is called for an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The action was asked for (and recorded).
    Started,
    /// The action answers (after a hold was released).
    Answered,
}

/// Called at each [`Step`] of every action.
type Witness = Box<dyn Fn(Step, &Asked) + Send + Sync>;

/// Records the actions asked for and answers the outcomes a test set.
#[derive(Default)]
pub struct FakeActions {
    log: Mutex<Log>,
    /// Told when each action starts and answers.
    witness: Mutex<Option<Witness>>,
    /// Signalled when an action is recorded or the hold is released.
    changed: Condvar,
    offered: Mutex<Option<Offered>>,
    search: Mutex<Option<Search>>,
    install_updates: Mutex<Option<Outcome<UpdatesInstalled>>>,
    install_package: Mutex<Option<Outcome<Told>>>,
    remove_packages: Mutex<Option<Outcome<PackageRuns>>>,
    export_packages: Mutex<Option<Outcome<PackageRuns>>>,
    device_action: Mutex<Option<Outcome<Told>>>,
    scan_hardware: Mutex<Option<Outcome<Told>>>,
    unload: Mutex<Option<Outcome<Told>>>,
    /// A search waits while this is set (see [`FakeActions::hold_search`]).
    search_held: AtomicBool,
    /// How many searches a set `halt` ended.
    searches_halted: AtomicUsize,
}

/// The actions asked for, and whether they are held.
#[derive(Default)]
struct Log {
    asked: Vec<Asked>,
    held: bool,
}

/// The value set in `slot`, or `unset` when none was.
fn answer<T: Clone>(slot: &Mutex<Option<T>>, unset: T) -> T {
    slot.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(unset)
}

fn set<T>(slot: &Mutex<Option<T>>, value: T) {
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(value);
}

impl FakeActions {
    /// The actions asked for so far, in order.
    pub fn asked(&self) -> Vec<Asked> {
        self.log().asked.clone()
    }
    fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Records `asked`, then waits while the actions are held; the
    /// witness, if any, is told when it starts and when it answers.
    fn note(&self, asked: Asked) {
        self.tell(Step::Started, &asked);
        let mut log = self.log();
        log.asked.push(asked.clone());
        self.changed.notify_all();
        while log.held {
            log = self.changed.wait(log).unwrap_or_else(|e| e.into_inner());
        }
        drop(log);
        self.tell(Step::Answered, &asked);
    }
    fn tell(&self, step: Step, asked: &Asked) {
        if let Some(witness) = self.witness.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            witness(step, asked);
        }
    }

    /// Calls `witness` when each action from now on starts and answers, so
    /// a test can put the adapter's actions in one sequence with what
    /// else ran (a program runner's launches, say).
    pub fn witness(&self, witness: impl Fn(Step, &Asked) + Send + Sync + 'static) {
        *self.witness.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(witness));
    }

    /// Every action asked from now on runs (is recorded) but does not
    /// answer until [`FakeActions::release`].
    pub fn hold(&self) {
        self.log().held = true;
    }
    /// The held actions answer.
    pub fn release(&self) {
        self.log().held = false;
        self.changed.notify_all();
    }
    /// Waits until `n` actions were asked for (a few seconds at most).
    pub fn wait_for(&self, n: usize) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut log = self.log();
        while log.asked.len() < n {
            let left = end.checked_duration_since(std::time::Instant::now()).unwrap_or_else(|| panic!("{n} actions were not asked for: {:?}", log.asked));
            log = self.changed.wait_timeout(log, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// What the adapter offers from now on (every family until set).
    pub fn offer(&self, offered: Offered) {
        set(&self.offered, offered);
    }

    // What each action answers from now on.
    pub fn answer_search(&self, search: Search) {
        set(&self.search, search);
    }
    pub fn answer_install_updates(&self, outcome: Outcome<UpdatesInstalled>) {
        set(&self.install_updates, outcome);
    }
    pub fn answer_install_package(&self, outcome: Outcome<Told>) {
        set(&self.install_package, outcome);
    }
    pub fn answer_remove_packages(&self, outcome: Outcome<PackageRuns>) {
        set(&self.remove_packages, outcome);
    }
    pub fn answer_export_packages(&self, outcome: Outcome<PackageRuns>) {
        set(&self.export_packages, outcome);
    }
    pub fn answer_device_action(&self, outcome: Outcome<Told>) {
        set(&self.device_action, outcome);
    }
    pub fn answer_scan_hardware(&self, outcome: Outcome<Told>) {
        set(&self.scan_hardware, outcome);
    }
    pub fn answer_unload(&self, outcome: Outcome<Told>) {
        set(&self.unload, outcome);
    }

    pub fn offers(&self) -> Offered {
        answer(&self.offered, Offered::ALL)
    }

    /// From now on a search waits, like a slow one, until its `halt` is
    /// set (it then fails) or [`FakeActions::release_search`] is called.
    pub fn hold_search(&self) {
        self.search_held.store(true, Ordering::SeqCst);
    }
    pub fn release_search(&self) {
        self.search_held.store(false, Ordering::SeqCst);
    }
    /// How many held searches ended because their `halt` was set.
    pub fn searches_halted(&self) -> usize {
        self.searches_halted.load(Ordering::SeqCst)
    }

    // The adapter's actions, recorded and answered.
    pub fn search_updates(&self, halt: &AtomicBool) -> Search {
        self.note(Asked::SearchUpdates);
        while self.search_held.load(Ordering::SeqCst) {
            if halt.load(Ordering::SeqCst) {
                self.searches_halted.fetch_add(1, Ordering::SeqCst);
                return Search::Failed("halted".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        answer(&self.search, Search::Unsupported)
    }
    pub fn install_updates(&self, ids: &[String], restore_point: bool) -> Outcome<UpdatesInstalled> {
        self.note(Asked::InstallUpdates { ids: ids.to_vec(), restore_point });
        answer(&self.install_updates, Outcome::Unsupported)
    }
    pub fn install_package(&self, path: &str, restore_point: bool) -> Outcome<Told> {
        self.note(Asked::InstallPackage { path: path.into(), restore_point });
        answer(&self.install_package, Outcome::Unsupported)
    }
    pub fn remove_packages(&self, names: &[String], force: bool, restore_point: bool) -> Outcome<PackageRuns> {
        self.note(Asked::RemovePackages { names: names.to_vec(), force, restore_point });
        answer(&self.remove_packages, Outcome::Unsupported)
    }
    pub fn export_packages(&self, names: &[String], folder: &str) -> Outcome<PackageRuns> {
        self.note(Asked::ExportPackages { names: names.to_vec(), folder: folder.into() });
        answer(&self.export_packages, Outcome::Unsupported)
    }
    pub fn device_action(&self, action: DeviceAction, instance_id: &str, restore_point: bool) -> Outcome<Told> {
        self.note(Asked::DeviceAction { action, instance_id: instance_id.into(), restore_point });
        answer(&self.device_action, Outcome::Unsupported)
    }
    pub fn scan_hardware(&self) -> Outcome<Told> {
        self.note(Asked::ScanHardware);
        answer(&self.scan_hardware, Outcome::Unsupported)
    }
    pub fn unload(&self, service: &str) -> Outcome<Told> {
        self.note(Asked::Unload { service: service.into() });
        answer(&self.unload, Outcome::Unsupported)
    }
}

/// The action methods of a test fake's `impl DriversAdapter`:
/// `fake_actions!(field)` hands them to its [`FakeActions`] `field`;
/// `fake_actions!()` offers every family (as Windows does, so a page test
/// sees today's page) and answers every action as unsupported.
macro_rules! fake_actions {
    () => {
        fn offers(&self) -> $crate::addons::drivers::action::Offered {
            $crate::addons::drivers::action::Offered::ALL
        }
        fn search_updates(&self, _halt: &std::sync::atomic::AtomicBool) -> $crate::addons::drivers::action::Search {
            $crate::addons::drivers::action::Search::Unsupported
        }
        fn install_updates(&self, _ids: &[String], _restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::UpdatesInstalled> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
        fn install_package(&self, _path: &str, _restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
        fn remove_packages(&self, _names: &[String], _force: bool, _restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::PackageRuns> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
        fn export_packages(&self, _names: &[String], _folder: &str) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::PackageRuns> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
        fn device_action(&self, _action: $crate::addons::drivers::engine::DeviceAction, _instance_id: &str, _restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
        fn scan_hardware(&self) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
        fn unload(&self, _service: &str) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            $crate::addons::drivers::action::Outcome::Unsupported
        }
    };
    ($field:ident) => {
        fn offers(&self) -> $crate::addons::drivers::action::Offered {
            self.$field.offers()
        }
        fn search_updates(&self, halt: &std::sync::atomic::AtomicBool) -> $crate::addons::drivers::action::Search {
            self.$field.search_updates(halt)
        }
        fn install_updates(&self, ids: &[String], restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::UpdatesInstalled> {
            self.$field.install_updates(ids, restore_point)
        }
        fn install_package(&self, path: &str, restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            self.$field.install_package(path, restore_point)
        }
        fn remove_packages(&self, names: &[String], force: bool, restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::PackageRuns> {
            self.$field.remove_packages(names, force, restore_point)
        }
        fn export_packages(&self, names: &[String], folder: &str) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::PackageRuns> {
            self.$field.export_packages(names, folder)
        }
        fn device_action(&self, action: $crate::addons::drivers::engine::DeviceAction, instance_id: &str, restore_point: bool) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            self.$field.device_action(action, instance_id, restore_point)
        }
        fn scan_hardware(&self) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            self.$field.scan_hardware()
        }
        fn unload(&self, service: &str) -> $crate::addons::drivers::action::Outcome<$crate::addons::drivers::action::Told> {
            self.$field.unload(service)
        }
    };
}
pub(crate) use fake_actions;

/// An adapter that lists the devices and kernel drivers a test gave it
/// (none by default), reads no security setting, store, filter or
/// signature, and acts through its recording [`FakeActions`].
#[derive(Default)]
pub struct FakeAdapter {
    pub actions: FakeActions,
    devices: Vec<DeviceDriver>,
    kernel: Vec<KernelDriver>,
}

impl FakeAdapter {
    /// The fake offering only `offered`.
    pub fn offering(offered: Offered) -> Self {
        let fake = FakeAdapter::default();
        fake.actions.offer(offered);
        fake
    }

    /// The fake offering only `offered` and listing `devices` and `kernel`.
    pub fn listing(offered: Offered, devices: Vec<DeviceDriver>, kernel: Vec<KernelDriver>) -> Self {
        FakeAdapter { devices, kernel, ..FakeAdapter::offering(offered) }
    }
}

impl super::DriversAdapter for FakeAdapter {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Ok(self.devices.clone())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Ok(self.kernel.clone())
    }
    fn security(&self) -> SecurityReading {
        SecurityReading::unreadable("this adapter does not read the security settings")
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        Err("this adapter does not read the driver store".into())
    }
    fn filters(&self) -> FilterRead {
        FilterRead::Failed("this adapter does not list filters".into())
    }
    fn signature(&self, _path: &str) -> Signature {
        Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    fake_actions!(actions);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::drivers::DriversAdapter;

    #[test]
    fn it_offers_every_family_until_a_test_sets_what_it_offers() {
        assert_eq!(FakeAdapter::default().offers(), Offered::ALL);
        let store_only = Offered { reads_store: true, ..Offered::NONE };
        assert_eq!(FakeAdapter::offering(store_only).offers(), store_only);
    }

    #[test]
    fn it_records_each_action_with_its_arguments_and_answers_what_the_test_set() {
        let fake = FakeAdapter::default();
        let done = Outcome::Ran(super::super::action::Ran { restore_note: Some("Restore point created.".into()), restart: true, value: Told { message: "Done.".into(), error: false, output: "ok".into() } });
        fake.actions.answer_device_action(done.clone());
        fake.actions.answer_unload(Outcome::Cancelled("Cancelled.".into()));

        assert_eq!(fake.device_action(DeviceAction::Rollback, "PCI\\VEN_1", true), done);
        assert_eq!(fake.unload("acme"), Outcome::Cancelled("Cancelled.".into()));
        assert_eq!(fake.scan_hardware(), Outcome::Unsupported, "an outcome nobody set is unsupported");
        assert!(matches!(fake.search_updates(&AtomicBool::new(false)), Search::Unsupported));
        let names = vec!["oem1.inf".to_string(), "oem2.inf".to_string()];
        fake.actions.answer_remove_packages(Outcome::RestoreRefused("System Restore is off.".into()));
        fake.actions.answer_export_packages(Outcome::Failed("no folder".into()));
        fake.actions.answer_install_updates(Outcome::Cancelled("Cancelled.".into()));
        fake.actions.answer_install_package(Outcome::Failed("bad".into()));
        assert_eq!(fake.remove_packages(&names, true, false), Outcome::RestoreRefused("System Restore is off.".into()));
        assert_eq!(fake.export_packages(&names, "D:\\backup"), Outcome::Failed("no folder".into()));
        assert_eq!(fake.install_updates(&["u1".to_string()], true), Outcome::Cancelled("Cancelled.".into()));
        assert_eq!(fake.install_package("C:\\x.inf", false), Outcome::Failed("bad".into()));
        fake.actions.answer_scan_hardware(Outcome::Failed("later".into()));
        fake.actions.answer_search(Search::Failed("offline".into()));
        assert_eq!(fake.scan_hardware(), Outcome::Failed("later".into()), "an answer set later is used");
        assert!(matches!(fake.search_updates(&AtomicBool::new(false)), Search::Failed(e) if e == "offline"));

        assert_eq!(
            fake.actions.asked(),
            [
                Asked::DeviceAction { action: DeviceAction::Rollback, instance_id: "PCI\\VEN_1".into(), restore_point: true },
                Asked::Unload { service: "acme".into() },
                Asked::ScanHardware,
                Asked::SearchUpdates,
                Asked::RemovePackages { names: names.clone(), force: true, restore_point: false },
                Asked::ExportPackages { names, folder: "D:\\backup".into() },
                Asked::InstallUpdates { ids: vec!["u1".into()], restore_point: true },
                Asked::InstallPackage { path: "C:\\x.inf".into(), restore_point: false },
                Asked::ScanHardware,
                Asked::SearchUpdates,
            ]
        );
    }

    #[test]
    fn a_held_action_is_recorded_at_once_and_answers_only_once_released() {
        let fake = std::sync::Arc::new(FakeAdapter::default());
        fake.actions.hold();
        let running = {
            let fake = fake.clone();
            std::thread::spawn(move || fake.scan_hardware())
        };
        fake.actions.wait_for(1);
        assert_eq!(fake.actions.asked(), [Asked::ScanHardware]);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(!running.is_finished(), "a held action does not answer");
        fake.actions.release();
        assert_eq!(running.join().unwrap(), Outcome::Unsupported);
    }
}
