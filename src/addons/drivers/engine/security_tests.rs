//! Tests of the security band and the filter driver read.

use super::*;
use crate::addons::drivers::filters::{FilterDriver, FilterRead, NEEDS_ADMIN};
use crate::addons::drivers::SystemAdapter;
use crate::addons::until;
use std::sync::atomic::AtomicUsize;

#[test]
fn a_value_shows_as_on_off_or_unreadable() {
    assert_eq!(setting_of(&Reading::Value(1)), Setting::On);
    assert_eq!(setting_of(&Reading::Value(0)), Setting::Off);
    assert_eq!(setting_of(&Reading::Failed("access is denied".into())), Setting::Unreadable);
    assert_eq!(setting_of(&Reading::Value(7)), Setting::Unreadable, "an unexpected number is not guessed as off");
}

#[test]
fn every_state_has_its_own_text() {
    let texts = [Setting::On, Setting::Off, Setting::Unreadable].map(Setting::text);
    assert_eq!(texts.map(crate::i18n::t), ["On", "Off", "could not be read"]);
}

fn reading(memory: Reading, blocklist: Reading) -> SecurityReading {
    SecurityReading { kernel_isolation: memory, signing_policy: blocklist }
}

/// Words that name no system, so the band's rules are checked on every
/// system; each system's own words are checked in its submodule.
const WORDS: SecurityWords = SecurityWords {
    first: "First",
    second: "Second",
    both_unreadable: "both unreadable",
    first_unreadable: "first unreadable",
    second_unreadable: "second unreadable",
    first_off: "first off",
    second_off: "second off",
    link: None,
    read_only: "read only",
};

fn view(memory: Reading, blocklist: Reading) -> SecurityView {
    security_view_with(&WORDS, Some(&reading(memory, blocklist)))
}

#[test]
fn both_on_has_nothing_to_explain() {
    let v = view(Reading::Value(1), Reading::Value(1));
    assert_eq!(v.items, [("First", Some(Setting::On)), ("Second", Some(Setting::On))]);
    assert_eq!(v.note, "");
}

#[test]
fn an_off_setting_says_what_it_means() {
    let v = view(Reading::Value(1), Reading::Value(0));
    assert_eq!(v.items[1], ("Second", Some(Setting::Off)));
    assert_eq!(v.note, "second off");
    assert_eq!(view(Reading::Value(0), Reading::Value(1)).note, "first off");
    assert_eq!(view(Reading::Value(0), Reading::Value(0)).note, "first off second off");
}

#[test]
fn an_unreadable_value_says_so_and_is_not_called_off() {
    let denied = || Reading::Failed("access is denied".into());
    let both = view(denied(), denied());
    assert_eq!(both.items, [("First", Some(Setting::Unreadable)), ("Second", Some(Setting::Unreadable))]);
    assert_eq!(both.note, "both unreadable");
    let one = view(Reading::Value(1), denied());
    assert_eq!(one.items[0].1, Some(Setting::On), "the other value is still shown");
    assert_eq!(one.note, "second unreadable");
    assert_eq!(view(denied(), Reading::Value(0)).note, "first unreadable second off");
}

#[test]
fn before_the_first_read_nothing_is_claimed() {
    let v = security_view_with(&WORDS, None);
    assert_eq!(v.items, [("First", None), ("Second", None)]);
    assert_eq!(v.note, "Reading the security settings\u{2026}");
}

/// An adapter that answers the security band from a script, counts how
/// often it was asked and can hold the kernel read until released.
struct Fake {
    security: SecurityReading,
    asked: AtomicUsize,
    in_kernel: AtomicBool,
    release: AtomicBool,
    hold: bool,
    filters: FilterRead,
    filters_asked: AtomicUsize,
}

impl Fake {
    fn new(security: SecurityReading, hold: bool) -> Arc<Fake> {
        Fake::with_filters(security, hold, FilterRead::Filters(Vec::new()))
    }
    fn with_filters(security: SecurityReading, hold: bool, filters: FilterRead) -> Arc<Fake> {
        Arc::new(Fake {
            security,
            asked: AtomicUsize::new(0),
            in_kernel: AtomicBool::new(false),
            release: AtomicBool::new(!hold),
            hold,
            filters,
            filters_asked: AtomicUsize::new(0),
        })
    }
}

impl DriversAdapter for Fake {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Ok(Vec::new())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        self.in_kernel.store(true, Ordering::SeqCst);
        while self.hold && !self.release.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(Vec::new())
    }
    fn security(&self) -> SecurityReading {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.security.clone()
    }
    fn filters(&self) -> FilterRead {
        self.filters_asked.fetch_add(1, Ordering::SeqCst);
        self.filters.clone()
    }
    fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
        Err("this adapter does not read the driver store".into())
    }
    fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
        crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    crate::addons::drivers::fake::fake_actions!();
}

fn minifilter(name: &str) -> FilterDriver {
    FilterDriver { name: name.into(), altitude: "328010".into(), instances: 3, frame: 0 }
}

#[test]
fn a_listing_reads_the_loaded_filters_with_normal_rights_and_starts_nothing_elevated() {
    let (ctx, runner) = AddonContext::recording();
    let list = FilterRead::Filters(vec![minifilter("WdFilter")]);
    let fake = Fake::with_filters(reading(Reading::Value(1), Reading::Value(1)), false, list.clone());
    let hub = Hub::new(ctx, fake.clone());
    assert!(hub.lock().filters.is_none(), "nothing is read before the page asks");
    hub.refresh();
    until("the filters are read", || hub.lock().filters.is_some());
    assert_eq!(hub.lock().filters.as_deref(), Some(&list));
    assert_eq!(fake.filters_asked.load(Ordering::SeqCst), 1);
    assert!(runner.launches().is_empty(), "no PowerShell, no elevation prompt");
}

#[test]
fn filters_that_need_administrator_rights_say_so_and_nothing_is_started() {
    let (ctx, runner) = AddonContext::recording();
    let fake = Fake::with_filters(reading(Reading::Value(1), Reading::Value(1)), false, FilterRead::NeedsAdmin);
    let hub = Hub::new(ctx, fake);
    hub.refresh();
    until("the outcome is published", || hub.lock().filters.is_some());
    assert_eq!(hub.lock().filters.as_deref(), Some(&FilterRead::NeedsAdmin));
    assert!(runner.launches().is_empty(), "the page never asks for rights on its own");
}

#[test]
fn turning_off_while_the_listing_runs_drops_the_filter_read() {
    let (ctx, _) = AddonContext::recording();
    let fake = Fake::with_filters(reading(Reading::Value(1), Reading::Value(1)), true, FilterRead::Filters(vec![minifilter("WdFilter")]));
    let hub = Hub::new(ctx, fake.clone());
    hub.refresh();
    until("the listing is running", || fake.in_kernel.load(Ordering::SeqCst));
    hub.stop();
    fake.release.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(fake.filters_asked.load(Ordering::SeqCst), 0, "the filters are not read once the add-on is off");
    assert!(hub.lock().filters.is_none(), "and nothing is published");
}

#[test]
fn a_hub_that_was_stopped_starts_no_filter_read() {
    let (ctx, _) = AddonContext::recording();
    let fake = Fake::new(reading(Reading::Value(1), Reading::Value(1)), false);
    let hub = Hub::new(ctx, fake.clone());
    hub.stop();
    hub.refresh();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(fake.filters_asked.load(Ordering::SeqCst), 0);
}

/// Reads this PC's loaded filters (run with `--ignored --nocapture`, and
/// again as administrator: without rights it says so).
#[test]
#[ignore]
fn reads_the_loaded_filters_of_this_pc() {
    let read = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).filters();
    println!("{read:?}");
    match read {
        FilterRead::Filters(list) => assert!(list.iter().any(|f| !f.name.is_empty() && f.altitude.parse::<f64>().is_ok()), "{list:?}"),
        FilterRead::NeedsAdmin => println!("{}", crate::i18n::t(NEEDS_ADMIN)),
        FilterRead::Failed(why) => panic!("the read failed: {why}"),
    }
}

#[test]
fn a_listing_reads_the_security_band_with_normal_rights_and_starts_nothing_elevated() {
    let (ctx, runner) = AddonContext::recording();
    let fake = Fake::new(reading(Reading::Value(1), Reading::Value(0)), false);
    let hub = Hub::new(ctx, fake.clone());
    assert!(hub.lock().security.is_none(), "nothing is read before the page asks");
    hub.refresh();
    until("the band is read", || hub.lock().security.is_some());
    assert_eq!(hub.lock().security, Some(reading(Reading::Value(1), Reading::Value(0))));
    assert_eq!(fake.asked.load(Ordering::SeqCst), 1);
    assert!(runner.launches().is_empty(), "no PowerShell, no elevation: the registry is read in process");
}

#[test]
fn a_hub_that_was_stopped_reads_nothing_and_publishes_nothing() {
    let (ctx, _) = AddonContext::recording();
    let fake = Fake::new(reading(Reading::Value(1), Reading::Value(1)), false);
    let hub = Hub::new(ctx, fake.clone());
    hub.stop();
    hub.refresh();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(fake.asked.load(Ordering::SeqCst), 0, "nothing starts while off");
    assert!(hub.lock().security.is_none());
}

#[test]
fn turning_off_while_the_listing_runs_drops_the_security_read() {
    let (ctx, _) = AddonContext::recording();
    let fake = Fake::new(reading(Reading::Value(1), Reading::Value(1)), true);
    let hub = Hub::new(ctx, fake.clone());
    hub.refresh();
    until("the listing is running", || fake.in_kernel.load(Ordering::SeqCst));
    hub.stop();
    fake.release.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(fake.asked.load(Ordering::SeqCst), 0, "the band is not read once the add-on is off");
    assert!(hub.lock().security.is_none(), "and nothing is published");
}

/// Reads this PC's two values (run with `--ignored --nocapture`).
#[test]
#[ignore]
fn reads_the_security_values_of_this_pc() {
    let r = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).security();
    println!("memory integrity: {:?} -> {:?}", r.kernel_isolation, setting_of(&r.kernel_isolation));
    println!("blocklist: {:?} -> {:?}", r.signing_policy, setting_of(&r.signing_policy));
    println!("{:?}", security_view(Some(&r)));
    assert!(!matches!(r.kernel_isolation, Reading::Failed(_)), "read with normal rights: {:?}", r.kernel_isolation);
    assert!(!matches!(r.signing_policy, Reading::Failed(_)), "read with normal rights: {:?}", r.signing_policy);
}
