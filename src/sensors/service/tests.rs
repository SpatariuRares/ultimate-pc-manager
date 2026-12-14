use super::*;
use crate::sensors::model::{Device, Group, Instance, Unit};

mod groups_and_counters;
mod history_and_stats;

/// A provider that counts its reads and gives one reading.
struct Fake {
    name: &'static str,
    reads: Arc<AtomicUsize>,
    delay: Duration,
    problem: Option<String>,
}

impl Provider for Fake {
    fn name(&self) -> &'static str {
        self.name
    }
    fn availability(&mut self) -> Result<(), String> {
        self.problem.clone().map_or(Ok(()), Err)
    }
    fn read(&mut self, at: Instant) -> Vec<Reading> {
        std::thread::sleep(self.delay);
        let n = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
        vec![Reading::measure(&format!("{}.reads", self.name), Device::cpu("CPU"), Group::Clocks, "Reads", Unit::Percent, self.name, at).with(Some(n as f64), "")]
    }
    fn timeout(&self) -> Duration {
        Duration::from_millis(300)
    }
}

fn fake(name: &'static str, delay_ms: u64, problem: Option<&str>) -> (Factory, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let r = reads.clone();
    let problem = problem.map(String::from);
    let f: Factory = Arc::new(move || Box::new(Fake { name, reads: r.clone(), delay: Duration::from_millis(delay_ms), problem: problem.clone() }));
    (f, reads)
}

fn until(what: &str, cond: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn no_thread_runs_while_nobody_asks() {
    let (f, reads) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(service.threads(), 0);
    assert_eq!(reads.load(Ordering::SeqCst), 0, "nothing read");
}

#[test]
fn the_service_runs_while_at_least_one_asks() {
    let (f, _) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let first = service.interest();
    let second = service.interest();
    until("a worker", || service.threads() == 1);
    drop(first);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(service.threads(), 1, "still asked by the second");
    drop(second);
    until("no worker", || service.threads() == 0);
}

/// A provider whose every read waits for a permit the test sends (so
/// a test decides when a read ends instead of guessing with sleeps).
struct Gated {
    name: &'static str,
    /// Reads begun, counted when a read starts (before its permit).
    started: Arc<AtomicUsize>,
    permits: std::sync::mpsc::Receiver<()>,
}

impl Provider for Gated {
    fn name(&self) -> &'static str {
        self.name
    }
    fn read(&mut self, at: Instant) -> Vec<Reading> {
        let n = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.permits.recv();
        vec![Reading::measure(&format!("{}.reads", self.name), Device::cpu("CPU"), Group::Clocks, "Reads", Unit::Percent, self.name, at).with(Some(n as f64), "")]
    }
    fn timeout(&self) -> Duration {
        // Never "not responding" while a test holds its permit.
        Duration::from_secs(600)
    }
}

/// A gated provider, the count of its reads begun, and its permits.
fn gated(name: &'static str) -> (Factory, Arc<AtomicUsize>, std::sync::mpsc::Sender<()>) {
    let started = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = std::sync::mpsc::channel();
    let rx = Mutex::new(Some(rx));
    let s = started.clone();
    let f: Factory = Arc::new(move || Box::new(Gated { name, started: s.clone(), permits: rx.lock().unwrap().take().expect("built once per test") }));
    (f, started, tx)
}

#[test]
fn it_waits_for_every_provider_before_the_first_frame() {
    let (fast, fast_reads) = fake("fast", 0, None);
    let (slow, slow_reads, permit) = gated("slow");
    let service = SensorService::new(vec![fast, slow]);
    let interest = service.interest();
    until("the fast provider answered and the slow one is reading", || fast_reads.load(Ordering::SeqCst) >= 1 && slow_reads.load(Ordering::SeqCst) >= 1);
    until("the fast provider's report is in", || service.0.lock().slots.first().is_some_and(|s| s.report.is_some()));
    assert!(interest.latest().is_none(), "the slow provider has not answered yet");
    permit.send(()).unwrap();
    until("the first frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    assert!(frame.reading("fast.reads").is_some() && frame.reading("slow.reads").is_some());
}

#[test]
fn a_provider_stuck_past_its_timeout_does_not_hold_the_others() {
    let (ok, _) = fake("ok", 0, None);
    let (stuck, _) = fake("stuck", 3_000, None);
    let service = SensorService::new(vec![ok, stuck]);
    let interest = service.interest();
    until("the frame without the stuck provider", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    assert!(frame.reading("ok.reads").is_some());
    let stuck = frame.sources.iter().find(|s| s.name == "stuck").unwrap();
    assert_eq!(stuck.problem.as_deref(), Some("not responding"));
}

/// A provider that answers its first read, then misbehaves: `hang`
/// sleeps 3 s per read, otherwise it panics (a crashing vendor DLL).
struct Bad {
    hang: bool,
    reads: usize,
    dropped: Arc<AtomicUsize>,
}

impl Provider for Bad {
    fn name(&self) -> &'static str {
        "bad"
    }
    fn read(&mut self, at: Instant) -> Vec<Reading> {
        self.reads += 1;
        if self.reads > 1 {
            if self.hang {
                std::thread::sleep(Duration::from_secs(3));
            } else {
                panic!("vendor library crashed");
            }
        }
        vec![Reading::measure("bad.reads", Device::cpu("CPU"), Group::Clocks, "Bad", Unit::Percent, "bad", at).with(Some(1.0), "")]
    }
    fn timeout(&self) -> Duration {
        Duration::from_millis(200)
    }
}

impl Drop for Bad {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

fn bad(hang: bool) -> (Factory, Arc<AtomicUsize>) {
    let dropped = Arc::new(AtomicUsize::new(0));
    let d = dropped.clone();
    (Arc::new(move || Box::new(Bad { hang, reads: 0, dropped: d.clone() })), dropped)
}

/// After the bad provider answered once and then failed, only its
/// reading is unavailable, for `why`, and the other one goes on.
fn only_its_sensors_go_grey(hang: bool, why: &str) {
    let (ok, _) = fake("ok", 0, None);
    let (b, _) = bad(hang);
    let service = SensorService::new(vec![ok, b]);
    let interest = service.interest();
    interest.set_interval_ms(20);
    until("its sensors unavailable", || {
        interest.latest().and_then(|f| f.reading("bad.reads").map(|r| r.unavailable.clone())).flatten().is_some()
    });
    let frame = interest.latest().unwrap();
    assert_eq!(frame.reading("bad.reads").unwrap().unavailable.as_deref(), Some(why));
    assert_eq!(frame.sources.iter().find(|s| s.name == "bad").unwrap().problem.as_deref(), Some(why));
    let before = frame.reading("ok.reads").unwrap().value.unwrap();
    until("the other provider goes on", || interest.latest().unwrap().reading("ok.reads").unwrap().value.unwrap() > before);
}

#[test]
fn a_provider_that_stops_answering_greys_only_its_own_sensors() {
    only_its_sensors_go_grey(true, "not responding");
}

#[test]
fn a_provider_that_stops_answering_after_a_hidden_source_still_goes_grey() {
    // Nobody else publishes: the frame learns of the hang only by
    // matching each listed source to its own provider.
    let other: Factory = Arc::new(|| Box::new(OtherHardware));
    let (b, _) = bad(true);
    let service = SensorService::new(vec![other, b]);
    let interest = service.interest();
    interest.set_interval_ms(20);
    until("its sensors unavailable", || {
        interest.latest().and_then(|f| f.reading("bad.reads").map(|r| r.unavailable.clone())).flatten().is_some()
    });
    let frame = interest.latest().unwrap();
    assert_eq!(frame.sources.iter().find(|s| s.name == "bad").unwrap().problem.as_deref(), Some(NOT_RESPONDING));
}

#[test]
fn a_provider_that_crashes_greys_only_its_own_sensors() {
    only_its_sensors_go_grey(false, "stopped with an error");
}

#[test]
fn nobody_asking_drops_every_provider_so_their_libraries_unload() {
    let (b, dropped) = bad(false);
    let (ok, _) = fake("ok", 0, None);
    let service = SensorService::new(vec![ok, b]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    drop(interest);
    until("no worker", || service.threads() == 0);
    assert_eq!(dropped.load(Ordering::SeqCst), 1, "the provider (and its DLL) is gone");
}

/// A provider that cannot work here but lists the rows it would fill.
struct Missing;

impl Provider for Missing {
    fn name(&self) -> &'static str {
        "sdk"
    }
    fn availability(&mut self) -> Result<(), String> {
        Err("needs AMD's add-on".into())
    }
    fn unavailable_readings(&mut self, why: &str, at: Instant) -> Vec<Reading> {
        vec![Reading::measure("cpu.soc.power_w", Device::cpu("CPU"), Group::Powers, "SoC", Unit::Watt, "sdk", at).with(None, why)]
    }
    fn read(&mut self, _: Instant) -> Vec<Reading> {
        panic!("never read when unavailable")
    }
}

#[test]
fn a_provider_that_cannot_work_here_still_lists_its_rows_with_the_reason() {
    let f: Factory = Arc::new(|| Box::new(Missing));
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    until("the first frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    let soc = frame.reading("cpu.soc.power_w").expect("the row is listed");
    assert_eq!((soc.value, soc.unavailable.as_deref()), (None, Some("needs AMD's add-on")));
    assert_eq!(frame.sources[0].problem.as_deref(), Some("needs AMD's add-on"));
}

#[test]
fn a_provider_that_cannot_work_here_says_why() {
    let (ok, _) = fake("ok", 0, None);
    let (missing, reads) = fake("sdk", 0, Some("needs AMD's add-on"));
    let service = SensorService::new(vec![ok, missing]);
    let interest = service.interest();
    until("the first frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    let sdk = frame.sources.iter().find(|s| s.name == "sdk").unwrap();
    assert_eq!(sdk.problem.as_deref(), Some("needs AMD's add-on"));
    assert_eq!(frame.sources.iter().find(|s| s.name == "ok").unwrap().problem, None);
    assert_eq!(reads.load(Ordering::SeqCst), 0, "never read");
}

/// A source for hardware this PC does not have (an AMD SDK on an Intel PC).
struct OtherHardware;

impl Provider for OtherHardware {
    fn name(&self) -> &'static str {
        "amd-sdk"
    }
    fn availability(&mut self) -> Result<(), String> {
        Err("AMD processors only".into())
    }
    fn for_this_pc(&mut self) -> bool {
        false
    }
    fn unavailable_readings(&mut self, why: &str, at: Instant) -> Vec<Reading> {
        vec![Reading::measure("amd.package_c", Device::cpu("CPU"), Group::Temperatures, "Package", Unit::Celsius, "amd-sdk", at).with(None, why)]
    }
    fn read(&mut self, _at: Instant) -> Vec<Reading> {
        unreachable!("never available")
    }
}

#[test]
fn a_source_for_hardware_this_pc_lacks_is_not_listed_and_shows_no_rows() {
    let (ok, _) = fake("ok", 0, None);
    let (missing, _) = fake("sdk", 0, Some("needs AMD's add-on"));
    let other: Factory = Arc::new(|| Box::new(OtherHardware));
    let service = SensorService::new(vec![ok, missing, other]);
    let interest = service.interest();
    until("the first frame", || interest.latest().is_some());
    let frame = interest.latest().unwrap();
    let names: Vec<_> = frame.sources.iter().map(|s| s.name).collect();
    assert_eq!(names, vec!["ok", "sdk"], "the AMD source is not listed on an Intel PC; one with a problem still is");
    assert!(frame.readings().all(|r| r.source != "amd-sdk"), "and none of its rows shows");
}

#[test]
fn it_reads_at_the_update_speed_and_not_while_paused() {
    let (f, reads, permit) = gated("a");
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    interest.set_interval_ms(10);
    for _ in 0..4 {
        permit.send(()).unwrap();
    }
    // Four reads ended at the update speed; the fifth waits for its permit.
    until("several reads", || reads.load(Ordering::SeqCst) == 5);
    interest.set_interval_ms(0);
    // The read in progress ends; Paused is set, so no other begins.
    for _ in 0..10 {
        permit.send(()).unwrap();
    }
    until("the read in progress is shown", || interest.latest().and_then(|f| f.reading("a.reads").and_then(|r| r.value)) == Some(5.0));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(reads.load(Ordering::SeqCst), 5, "Paused: no reads");
    interest.read_now();
    until("one read on Refresh", || reads.load(Ordering::SeqCst) == 6);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(reads.load(Ordering::SeqCst), 6, "only one");
}

#[test]
fn each_new_frame_has_a_higher_number_even_after_a_restart() {
    let (f, _) = fake("a", 0, None);
    let service = SensorService::new(vec![f]);
    let interest = service.interest();
    until("a frame", || interest.latest().is_some());
    let first = interest.latest().unwrap().seq;
    drop(interest);
    let interest = service.interest();
    assert!(interest.latest().is_none(), "a new run waits again");
    until("a frame", || interest.latest().is_some());
    assert!(interest.latest().unwrap().seq > first);
}
