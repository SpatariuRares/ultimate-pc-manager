//! The contract on turning an add-on off and closing the app: operations that
//! cannot be interrupted, the install queue, and unsaved work.

use super::*;

/// An add-on whose "install" (started by Refresh) runs a program
/// through the executor and must not be cut short.
struct Installer {
    context: Option<AddonContext>,
    generation: crate::platform::Generation,
    running: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    result: std::sync::Arc<std::sync::Mutex<Option<u64>>>,
}

impl Addon for Installer {
    fn id(&self) -> &'static str {
        "installer"
    }
    fn name(&self) -> &'static str {
        "Installer"
    }
    fn description(&self) -> &'static str {
        "Installs things."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "On install" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
    }
    fn stop(&mut self) {
        let mut result = self.result.lock().unwrap();
        self.generation.bump();
        *result = None;
    }
    fn uninterruptible(&self) -> bool {
        self.running.load(std::sync::atomic::Ordering::SeqCst) > 0
    }
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn refresh(&mut self) {
        let (ctx, generation, running, result) =
            (self.context.clone().unwrap(), self.generation.clone(), self.running.clone(), self.result.clone());
        let born = generation.current();
        running.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move || {
            let output = std::env::temp_dir().join(format!("upm-contract-{}-{:?}.txt", std::process::id(), std::thread::current().id()));
            let _ = ctx.run("winget", &["install", "thing"], &output, &std::sync::atomic::AtomicBool::new(false), &mut |_| {});
            let _ = std::fs::remove_file(&output);
            let mut r = result.lock().unwrap();
            if generation.current() == born {
                *r = Some(born);
            }
            drop(r);
            running.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    }
}

#[test]
fn turning_off_during_an_uninterruptible_operation_waits_for_its_end() {
    let running = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let result = std::sync::Arc::new(std::sync::Mutex::new(None));
    let installer = Installer { context: None, generation: Default::default(), running: running.clone(), result: result.clone() };
    let entries = vec![Entry::Core(Core::Summary), Entry::Addon(Box::new(installer))];
    let (mut host, runner) = AddonHost::for_tests_with(entries, &json!({}));
    runner.hold();
    assert!(host.refresh("installer"));
    runner.wait_for(1);

    assert!(host.set_enabled("installer", false));
    assert!(host.is_stopping("installer"), "the switch shows it turns off when done");
    assert!(host.visible().contains(&"installer"), "it stays in the menu meanwhile");
    assert_eq!(host.resolve_page("installer"), "installer", "its open page stays open");
    assert_eq!(
        use_every_hook(&mut host, "installer"),
        vec![false, false, true, false],
        "only its page, to follow the operation: no refresh, sample or status area"
    );
    assert!(!host.set_enabled("installer", true), "cannot turn back on while waiting");
    assert!(host.settle().is_empty(), "still running");
    assert!(host.is_stopping("installer"));
    let mut saved = json!({});
    host.write_section(&mut saved);
    assert_eq!(saved["installer"]["enabled"], json!(true), "saved off only once it is off");

    runner.release();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while running.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(host.settle(), vec!["installer"], "off once the operation ended");
    assert!(!host.is_stopping("installer"));
    assert!(!host.is_enabled("installer"));
    assert!(!host.visible().contains(&"installer"), "gone from the menu");
    assert_eq!(host.resolve_page("installer"), SUMMARY, "its open page gives way to Summary");
    assert_eq!(use_every_hook(&mut host, "installer"), vec![false, false, false, false]);
    host.write_section(&mut saved);
    assert_eq!(saved["installer"]["enabled"], json!(false), "and the choice is saved");
    assert!(host.settle().is_empty(), "settled once");
    assert!(host.set_enabled("installer", true));
    assert_eq!(*result.lock().unwrap(), None, "the late result of the old operation is dropped");
}

/// An add-on whose Refresh asks the install queue for an install
/// (noting whether it got its turn) and which notes every "packages
/// changed" it is told, with who changed them.
struct Queuer {
    id: &'static str,
    context: Option<AddonContext>,
    ran: std::sync::Arc<std::sync::Mutex<Vec<bool>>>,
    told: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl Queuer {
    fn new(id: &'static str) -> (Self, std::sync::Arc<std::sync::Mutex<Vec<bool>>>, std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>) {
        let (ran, told) = (std::sync::Arc::default(), std::sync::Arc::default());
        (Queuer { id, context: None, ran: std::sync::Arc::clone(&ran), told: std::sync::Arc::clone(&told) }, ran, told)
    }
}

impl Addon for Queuer {
    fn id(&self) -> &'static str {
        self.id
    }
    fn name(&self) -> &'static str {
        "Queuer"
    }
    fn description(&self) -> &'static str {
        "Installs through the queue."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "On install" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn start(&mut self, context: &AddonContext) {
        self.context = Some(context.clone());
    }
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn refresh(&mut self) {
        let (ctx, ran, id) = (self.context.clone().unwrap(), self.ran.clone(), self.id);
        std::thread::spawn(move || {
            let request = crate::platform::install_queue::Request { addon: id, name: "Queuer", work: crate::platform::install_queue::Work::Install, items: vec![("winget".into(), "Vendor.App".into())] };
            // The turn (if any) is given back before `ran` tells.
            let got = ctx.install_queue().enter(request, |_| {}).is_some();
            ran.lock().unwrap().push(got);
        });
    }
    fn packages_changed(&mut self, by: &'static str) {
        self.told.lock().unwrap().push(by);
    }
}

#[test]
fn turning_an_addon_off_withdraws_its_requests_waiting_for_the_install_queue() {
    let (queuer, ran, _) = Queuer::new("queuer");
    let (mut host, _) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(queuer))], &json!({}));
    let queue = host.context().install_queue().clone();
    let held = queue.enter(crate::platform::install_queue::Request { addon: "other", name: "Other", work: crate::platform::install_queue::Work::Update, items: vec![] }, |_| {}).unwrap();
    assert!(host.refresh("queuer"));
    crate::addons::until("its request waits", || queue.waiting() == 1);

    assert!(host.set_enabled("queuer", false));
    crate::addons::until("its request is withdrawn", || !ran.lock().unwrap().is_empty());
    assert_eq!(*ran.lock().unwrap(), [false], "it never got the queue");
    assert_eq!(queue.waiting(), 0);
    drop(held);
}

#[test]
fn the_addons_that_are_on_are_told_once_when_a_queue_job_ends() {
    let (on, ran, told_on) = Queuer::new("on");
    let (off, _, told_off) = Queuer::new("off");
    let entries = vec![Entry::Addon(Box::new(on)), Entry::Addon(Box::new(off))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({ "off": { "enabled": false } }));
    host.tell_package_changes();
    assert!(told_on.lock().unwrap().is_empty(), "no job ended yet");

    assert!(host.refresh("on"));
    crate::addons::until("the job ends", || !ran.lock().unwrap().is_empty());
    assert!(told_on.lock().unwrap().is_empty(), "told by the host, not by the queue's thread");
    host.tell_package_changes();
    assert_eq!(*told_on.lock().unwrap(), ["on"], "the add-on that ran the job is told too");
    assert!(told_off.lock().unwrap().is_empty(), "an add-on that is off is not told");
    host.tell_package_changes();
    assert_eq!(told_on.lock().unwrap().len(), 1, "told once");
}

/// What the [`Notebook`] add-on did, seen by the test.
#[derive(Default)]
struct Notes {
    /// Work not saved yet (turning off would lose it).
    dirty: bool,
    /// Whether Save manages to save (false: its dialog was cancelled).
    save_works: bool,
    saved: usize,
    stopped: usize,
}

/// An add-on holding work that turning it off would lose.
struct Notebook(std::sync::Arc<std::sync::Mutex<Notes>>);

impl Addon for Notebook {
    fn id(&self) -> &'static str {
        "notebook"
    }
    fn name(&self) -> &'static str {
        "Notebook"
    }
    fn description(&self) -> &'static str {
        "Keeps notes."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "Never" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn stop(&mut self) {
        let mut n = self.0.lock().unwrap();
        n.stopped += 1;
        n.dirty = false;
    }
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::UnsavedWork => Some(Capability::UnsavedWork(self)),
            _ => None,
        }
    }
}

impl UnsavedWork for Notebook {
    fn unsaved_work(&self) -> Option<&'static str> {
        self.0.lock().unwrap().dirty.then_some("The notes are not saved.")
    }
    fn save_work(&mut self) -> bool {
        let mut n = self.0.lock().unwrap();
        if n.save_works {
            n.saved += 1;
            n.dirty = false;
        }
        n.save_works
    }
}

/// A host with the Notebook on, holding unsaved work; the notes too.
fn notebook(save_works: bool) -> (AddonHost, std::sync::Arc<std::sync::Mutex<Notes>>) {
    let notes = std::sync::Arc::new(std::sync::Mutex::new(Notes { dirty: true, save_works, ..Default::default() }));
    let entries = vec![Entry::Core(Core::Summary), Entry::Addon(Box::new(Notebook(notes.clone())))];
    (AddonHost::for_tests_with(entries, &json!({})).0, notes)
}

#[test]
fn turning_off_with_unsaved_work_asks_first_and_keeps_it_on_meanwhile() {
    let (mut host, notes) = notebook(true);
    assert!(host.set_enabled("notebook", false));
    assert_eq!(host.off_question(), Some(OffQuestion { id: "notebook", name: "Notebook", question: "The notes are not saved." }));
    assert!(host.is_enabled("notebook"), "still on until the user answers");
    assert_eq!(notes.lock().unwrap().stopped, 0, "nothing stopped yet");
}

#[test]
fn save_on_the_question_saves_then_turns_off() {
    let (mut host, notes) = notebook(true);
    host.set_enabled("notebook", false);
    assert!(host.answer_off(OffAnswer::Save), "the state changed: save the section");
    let n = notes.lock().unwrap();
    assert_eq!((n.saved, n.stopped), (1, 1));
    drop(n);
    assert!(!host.is_enabled("notebook"));
    assert_eq!(host.off_question(), None);
}

#[test]
fn discard_on_the_question_turns_off_without_saving() {
    let (mut host, notes) = notebook(true);
    host.set_enabled("notebook", false);
    assert!(host.answer_off(OffAnswer::Discard));
    let n = notes.lock().unwrap();
    assert_eq!((n.saved, n.stopped), (0, 1));
    drop(n);
    assert!(!host.is_enabled("notebook"));
    assert_eq!(host.off_question(), None);
}

#[test]
fn cancel_on_the_question_leaves_it_on_with_its_work() {
    let (mut host, notes) = notebook(true);
    host.set_enabled("notebook", false);
    assert!(!host.answer_off(OffAnswer::Cancel), "nothing changed");
    assert!(host.is_enabled("notebook"));
    assert_eq!(notes.lock().unwrap().stopped, 0);
    assert!(notes.lock().unwrap().dirty, "its work is kept");
    assert_eq!(host.off_question(), None);
}

#[test]
fn a_save_that_does_not_happen_leaves_it_on() {
    let (mut host, notes) = notebook(false);
    host.set_enabled("notebook", false);
    assert!(!host.answer_off(OffAnswer::Save));
    assert!(host.is_enabled("notebook"), "the work would be lost: it stays on");
    assert_eq!(notes.lock().unwrap().stopped, 0);
    assert_eq!(host.off_question(), None);
}

#[test]
fn without_unsaved_work_it_turns_off_without_a_question() {
    let (mut host, notes) = notebook(true);
    notes.lock().unwrap().dirty = false;
    host.set_enabled("notebook", false);
    assert_eq!(host.off_question(), None);
    assert!(!host.is_enabled("notebook"));
}

#[test]
fn a_question_whose_work_is_gone_is_dropped() {
    let (mut host, notes) = notebook(true);
    host.set_enabled("notebook", false);
    notes.lock().unwrap().dirty = false;
    assert_eq!(host.off_question(), None, "nothing left to lose");
    host.settle();
    notes.lock().unwrap().dirty = true;
    assert_eq!(host.off_question(), None, "an old question does not come back");
}

#[test]
fn without_unsaved_work_the_app_closes_at_once() {
    let (mut host, notes) = notebook(true);
    notes.lock().unwrap().dirty = false;
    assert!(host.request_close());
    assert_eq!(host.close_save_question(), None);
}

#[test]
fn closing_with_unsaved_work_asks_the_same_question_first() {
    let (mut host, notes) = notebook(true);
    assert!(!host.request_close(), "the app stays open until the user answers");
    assert_eq!(host.close_save_question(), Some(OffQuestion { id: "notebook", name: "Notebook", question: "The notes are not saved." }));
    assert_eq!(notes.lock().unwrap().stopped, 0, "nothing stopped yet");
}

#[test]
fn save_on_the_close_question_saves_then_lets_the_app_close() {
    let (mut host, notes) = notebook(true);
    host.request_close();
    assert!(host.answer_close(OffAnswer::Save));
    assert_eq!(notes.lock().unwrap().saved, 1);
    assert!(host.is_enabled("notebook"), "closing the app does not turn it off");
    assert_eq!(host.close_save_question(), None);
    assert!(host.request_close(), "nothing left to lose: the close goes through");
}

#[test]
fn a_save_that_does_not_happen_keeps_the_app_open_with_the_work() {
    let (mut host, notes) = notebook(false);
    host.request_close();
    assert!(!host.answer_close(OffAnswer::Save));
    assert!(notes.lock().unwrap().dirty, "the work stays unsaved");
    assert_eq!(host.close_save_question(), None, "the question is closed");
}

#[test]
fn discard_on_the_close_question_drops_the_work_and_lets_the_app_close() {
    let (mut host, notes) = notebook(true);
    host.request_close();
    assert!(host.answer_close(OffAnswer::Discard));
    let n = notes.lock().unwrap();
    assert_eq!((n.saved, n.stopped, n.dirty), (0, 1, false), "stopped: its work and threads are gone");
    drop(n);
    assert!(host.is_enabled("notebook"), "it stays on for the next start");
    assert!(host.request_close());
}

#[test]
fn cancel_on_the_close_question_keeps_the_app_open_and_the_work() {
    let (mut host, notes) = notebook(true);
    host.request_close();
    assert!(!host.answer_close(OffAnswer::Cancel));
    let n = notes.lock().unwrap();
    assert_eq!((n.saved, n.stopped, n.dirty), (0, 0, true));
    drop(n);
    assert_eq!(host.close_save_question(), None);
}

#[test]
fn closing_replaces_a_pending_off_question() {
    let (mut host, _) = notebook(true);
    host.set_enabled("notebook", false);
    host.request_close();
    assert_eq!(host.off_question(), None, "one question at a time");
    assert!(host.close_save_question().is_some());
}
