//! Tests of the driver store read.

use super::*;
use crate::addons::drivers::store::StoreDevice;
use crate::addons::until;
use std::sync::atomic::AtomicUsize;

/// An adapter whose store read answers from a value and can be held.
struct Store {
    answer: Result<Vec<StorePackage>, String>,
    hold: bool,
    asked: AtomicUsize,
    in_read: AtomicBool,
    release: AtomicBool,
}

impl Store {
    fn new(answer: Result<Vec<StorePackage>, String>, hold: bool) -> Arc<Store> {
        Arc::new(Store { answer, hold, asked: AtomicUsize::new(0), in_read: AtomicBool::new(false), release: AtomicBool::new(false) })
    }
}

impl DriversAdapter for Store {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Ok(Vec::new())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Ok(Vec::new())
    }
    fn store(&self) -> Result<Vec<StorePackage>, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.in_read.store(true, Ordering::SeqCst);
        while self.hold && !self.release.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.answer.clone()
    }
    fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
        crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
    }
    fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
        crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
    }
    fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
        crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    crate::addons::drivers::fake::fake_actions!();
}

fn package(name: &str) -> StorePackage {
    StorePackage {
        published: name.into(),
        original: "x.inf".into(),
        devices: vec![StoreDevice { instance_id: "ROOT\\X\\0".into(), name: "X".into() }],
        ..Default::default()
    }
}

#[test]
fn a_listing_reads_the_driver_store_with_normal_rights_and_starts_nothing_elevated() {
    let (ctx, runner) = AddonContext::recording();
    let adapter = Store::new(Ok(vec![package("oem1.inf"), package("oem2.inf")]), false);
    let hub = Hub::new(ctx, adapter.clone());
    assert!(hub.lock().store.is_empty() && !hub.lock().store_reading, "nothing is read before the page asks");
    hub.refresh();
    until("the store is read", || hub.lock().store.len() == 2);
    let st = hub.lock();
    assert!(!st.store_reading && st.store_error.is_none());
    drop(st);
    assert_eq!(adapter.asked.load(Ordering::SeqCst), 1);
    assert!(runner.launches().is_empty(), "no PowerShell, no elevation, no UAC prompt");
}

#[test]
fn a_failed_store_read_keeps_its_reason_and_no_rows() {
    let (ctx, _) = AddonContext::recording();
    let hub = Hub::new(ctx, Store::new(Err("pnputil is missing".into()), false));
    hub.refresh();
    until("the read ends", || !hub.lock().store_reading && hub.lock().store_error.is_some());
    assert_eq!(hub.lock().store_error.as_deref(), Some("pnputil is missing"));
    assert!(hub.lock().store.is_empty());
}

#[test]
fn the_store_is_read_after_the_other_lists_which_do_not_wait_for_it() {
    let (ctx, _) = AddonContext::recording();
    let adapter = Store::new(Ok(vec![package("oem1.inf")]), true);
    let hub = Hub::new(ctx, adapter.clone());
    hub.refresh();
    until("the store read starts", || adapter.in_read.load(Ordering::SeqCst));
    assert!(!hub.lock().listing, "the devices and kernel drivers are already published");
    assert!(hub.lock().store_reading, "and the store is still being read");
    adapter.release.store(true, Ordering::SeqCst);
    until("the store is shown", || hub.lock().store.len() == 1);
}

#[test]
fn a_hub_that_was_stopped_reads_no_store() {
    let (ctx, _) = AddonContext::recording();
    let adapter = Store::new(Ok(vec![package("oem1.inf")]), false);
    let hub = Hub::new(ctx, adapter.clone());
    hub.stop();
    hub.refresh();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(adapter.asked.load(Ordering::SeqCst), 0, "nothing starts while off");
    assert!(hub.lock().store.is_empty());
}

#[test]
fn turning_off_while_the_store_is_read_drops_its_result() {
    let (ctx, _) = AddonContext::recording();
    let adapter = Store::new(Ok(vec![package("oem1.inf")]), true);
    let hub = Hub::new(ctx, adapter.clone());
    hub.refresh();
    until("the store read is running", || adapter.in_read.load(Ordering::SeqCst));
    hub.stop();
    adapter.release.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let st = hub.lock();
    assert!(st.store.is_empty() && st.store_error.is_none(), "nothing is published");
    assert!(!st.store_reading, "and the page is not left reading");
}

#[test]
fn a_store_read_replaces_the_last_one_and_a_failure_drops_the_rows() {
    let mut st = State::default();
    publish_store(&mut st, Err("no drivers here".into()));
    assert_eq!(st.store_error.as_deref(), Some("no drivers here"));
    publish_store(&mut st, Ok(vec![package("oem1.inf")]));
    assert!(st.store_error.is_none() && st.store.len() == 1, "a good read clears the error");
    publish_store(&mut st, Err("again".into()));
    assert!(st.store.is_empty(), "a failed read drops the old rows");
}

/// Reads this PC's driver store (run with `--ignored --nocapture`).
#[test]
#[ignore]
fn reads_the_driver_store_of_this_pc() {
    use crate::addons::drivers::store::{classify, StoreFigures};
    let started = std::time::Instant::now();
    let list = crate::addons::drivers::SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).store().expect("the store is read with normal rights");
    println!("{} packages in {:?}", list.len(), started.elapsed());
    let measured = list.iter().filter(|p| p.size.is_some()).count();
    println!("{measured} with a size");
    println!("{:?}", StoreFigures::of(&list, &classify(&list)));
    assert!(!list.is_empty());
    assert!(measured * 10 >= list.len() * 9, "the packages' folders are found: {measured} of {}", list.len());
}
