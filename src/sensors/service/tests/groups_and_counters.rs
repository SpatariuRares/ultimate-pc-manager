//! The provider groups an interest wakes, and what the counter providers
//! counted.

use super::*;

// ---- provider groups (spec #77, D1)

fn two_groups() -> (SensorService, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let (counters, counter_reads) = fake("counters", 0, None);
    let (hardware, hardware_reads) = fake("hardware", 0, None);
    (SensorService::grouped(vec![(ProviderGroup::Counters, counters), (ProviderGroup::Hardware, hardware)]), counter_reads, hardware_reads)
}

#[test]
fn an_interest_in_the_counters_wakes_only_the_counter_providers() {
    let (service, counter_reads, hardware_reads) = two_groups();
    let _interest = service.interest_in(ProviderGroup::Counters);
    until("the counters read", || counter_reads.load(Ordering::SeqCst) >= 1);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(service.threads_in(ProviderGroup::Hardware), 0, "no hardware thread");
    assert_eq!(service.threads(), 1);
    assert_eq!(hardware_reads.load(Ordering::SeqCst), 0, "the hardware is never read");
}

#[test]
fn the_hardware_stops_with_the_last_surface_while_the_counters_go_on() {
    let (service, counter_reads, hardware_reads) = two_groups();
    let always = service.interest_in(ProviderGroup::Counters);
    let page = service.interest();
    until("both groups read", || counter_reads.load(Ordering::SeqCst) >= 1 && hardware_reads.load(Ordering::SeqCst) >= 1);
    assert_eq!(service.threads(), 2);
    drop(page);
    until("the hardware stopped", || service.threads_in(ProviderGroup::Hardware) == 0);
    assert_eq!(service.threads_in(ProviderGroup::Counters), 1, "the counters are still read");
    assert!(always.latest().is_some());
    drop(always);
    until("nothing runs", || service.threads() == 0);
}

#[test]
fn the_counters_do_not_wait_for_slow_hardware() {
    let (counters, _) = fake("counters", 0, None);
    let (slow, slow_reads, permit) = gated("slow");
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, counters), (ProviderGroup::Hardware, slow)]);
    let always = service.interest_in(ProviderGroup::Counters);
    let page = service.interest();
    until("the slow hardware is reading", || slow_reads.load(Ordering::SeqCst) >= 1);
    until("the counters' first frame", || always.latest().is_some());
    assert!(page.latest().is_none(), "a page still waits for every provider it asked for");
    let frame = always.latest().unwrap();
    assert!(frame.reading("counters.reads").is_some());
    permit.send(()).unwrap();
    until("the page's first frame", || page.latest().is_some());
    assert!(page.latest().unwrap().reading("slow.reads").is_some());
}

#[test]
fn an_update_speed_sets_the_hardwares_and_never_the_counters_which_are_read_when_asked() {
    let (service, counter_reads, hardware_reads) = two_groups();
    let always = service.interest_in(ProviderGroup::Counters);
    let page = service.interest();
    until("one read each", || counter_reads.load(Ordering::SeqCst) >= 1 && hardware_reads.load(Ordering::SeqCst) >= 1);
    always.set_interval_ms(10);
    page.set_interval_ms(10);
    until("the hardware reads fast", || hardware_reads.load(Ordering::SeqCst) >= 5);
    assert_eq!(counter_reads.load(Ordering::SeqCst), 1, "no interval reads the counters");
    always.read_now();
    until("the counters read when asked", || counter_reads.load(Ordering::SeqCst) == 2);
}

#[test]
fn a_refresh_ticket_is_met_only_by_a_read_that_began_after_it() {
    let (f, started, permit) = gated("a");
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, f)]);
    let interest = service.interest_in(ProviderGroup::Counters);
    permit.send(()).unwrap();
    until("the first frame", || interest.latest().is_some());
    interest.set_interval_ms(0);
    let ticket = interest.read_now();
    until("the Refresh read began", || started.load(Ordering::SeqCst) == 2);
    assert!(interest.latest().is_some(), "the old frame is still the latest");
    assert!(interest.latest_after(&ticket).is_none(), "but it was read before the Refresh");
    permit.send(()).unwrap();
    until("the frame after the Refresh", || interest.latest_after(&ticket).is_some());
    assert_eq!(interest.latest_after(&ticket).unwrap().reading("a.reads").and_then(|r| r.value), Some(2.0));
}

// ---- counters: what is more than one plain number

/// A provider that counts disks: "0 C:" with a raw total, and "_Total".
struct Counting {
    name: &'static str,
    sets: Vec<CounterSet>,
    delay: Duration,
}

impl Provider for Counting {
    fn name(&self) -> &'static str {
        self.name
    }
    fn read(&mut self, _at: Instant) -> Vec<Reading> {
        std::thread::sleep(self.delay);
        Vec::new()
    }
    fn counted(&mut self) -> Vec<CounterSet> {
        self.sets.clone()
    }
    fn timeout(&self) -> Duration {
        Duration::from_millis(300)
    }
}

fn counting(name: &'static str, delay_ms: u64, sets: Vec<CounterSet>) -> Factory {
    Arc::new(move || Box::new(Counting { name, sets: sets.clone(), delay: Duration::from_millis(delay_ms) }))
}

fn disk_sets() -> Vec<CounterSet> {
    vec![CounterSet::new("dread", vec![Instance::new("0 C:", 2_000.0).with_raw(9_000_000), Instance::new("_Total", 2_000.0)])]
}

#[test]
fn a_frame_carries_what_a_provider_counted_with_its_instances_and_raw_values() {
    let service = SensorService::new(vec![counting("disks", 0, disk_sets())]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    let set = frame.counter("dread").expect("the counter is in the frame");
    assert!(set.answered());
    assert_eq!(set.instance("0 C:").map(|i| (i.value, i.raw)), Some((2_000.0, Some(9_000_000))));
    assert_eq!(set.instance("_Total").map(|i| i.raw), Some(None), "a total has no raw value here");
    assert!(frame.counter("nothing").is_none());
}

#[test]
fn what_a_stuck_provider_counted_is_not_shown() {
    let service = SensorService::new(vec![counting("stuck", 3_000, disk_sets())]);
    let interest = service.interest();
    until("the frame of a provider that is not responding", || interest.latest().is_some());
    assert!(interest.latest().unwrap().counter("dread").is_none_or(|c| !c.answered()), "a gap, not an old figure");
}

#[test]
fn what_a_provider_with_a_problem_counted_is_not_shown() {
    let f: Factory = Arc::new(|| {
        struct Down;
        impl Provider for Down {
            fn name(&self) -> &'static str {
                "down"
            }
            fn availability(&mut self) -> Result<(), String> {
                Err("counters are off".into())
            }
            fn read(&mut self, _at: Instant) -> Vec<Reading> {
                Vec::new()
            }
            fn counted(&mut self) -> Vec<CounterSet> {
                disk_sets()
            }
        }
        Box::new(Down)
    });
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    assert!(interest.latest().unwrap().counter("dread").is_none());
}

#[test]
fn the_first_provider_that_answered_a_counter_gives_it() {
    let empty = vec![CounterSet::new("dread", Vec::new())];
    let other = vec![CounterSet::new("dread", vec![Instance::new("1", 7.0)])];
    let service = SensorService::new(vec![counting("first", 0, empty), counting("second", 0, other), counting("third", 0, disk_sets())]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    assert_eq!(frame.counters.len(), 1, "one set per key");
    assert!(frame.counter("dread").unwrap().instance("1").is_some());
}

#[test]
fn a_provider_that_is_not_listed_is_left_out_of_the_sources_but_still_reports() {
    struct Quiet;
    impl Provider for Quiet {
        fn name(&self) -> &'static str {
            "quiet"
        }
        fn listed(&self) -> bool {
            false
        }
        fn read(&mut self, _at: Instant) -> Vec<Reading> {
            Vec::new()
        }
        fn machine(&mut self) -> Option<Arc<crate::perfdata::StaticInfo>> {
            Some(Arc::default())
        }
    }
    let quiet: Factory = Arc::new(|| Box::new(Quiet));
    let (shown, _) = fake("shown", 0, None);
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, quiet), (ProviderGroup::Counters, shown)]);
    let interest = service.interest_in(ProviderGroup::Counters);
    until("the facts", || interest.latest().is_some_and(|f| f.machine.is_some()));
    let names: Vec<&str> = interest.latest().unwrap().sources.iter().map(|s| s.name).collect();
    assert_eq!(names, ["shown"]);
}

#[test]
fn a_counter_provider_is_told_whether_the_hardware_is_looked_at() {
    struct Told(Arc<Mutex<Vec<bool>>>);
    impl Provider for Told {
        fn name(&self) -> &'static str {
            "told"
        }
        fn hardware_wanted(&mut self, wanted: bool) {
            self.0.lock().unwrap().push(wanted);
        }
        fn read(&mut self, _at: Instant) -> Vec<Reading> {
            Vec::new()
        }
    }
    let told = Arc::new(Mutex::new(Vec::new()));
    let t = told.clone();
    let f: Factory = Arc::new(move || Box::new(Told(t.clone())));
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, f)]);
    let always = service.interest_in(ProviderGroup::Counters);
    until("the first read", || !told.lock().unwrap().is_empty());
    assert_eq!(told.lock().unwrap().last(), Some(&false), "only the counters are asked for");
    let page = service.interest();
    always.read_now();
    until("a read told about the page", || told.lock().unwrap().last() == Some(&true));
    drop(page);
    always.read_now();
    until("a read told the page is gone", || told.lock().unwrap().last() == Some(&false));
}
