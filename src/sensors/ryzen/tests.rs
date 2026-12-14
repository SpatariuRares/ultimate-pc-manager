//! Tests for `crate::sensors::ryzen`.

use super::*;

fn ready() -> Probe {
    Probe { amd: true, sdk: Some(PathBuf::from(r"C:\AMD\SDK")), version: Some([3, 1, 1, 5478]), virtual_machine: false, admin: true, driver_running: true }
}

#[test]
fn the_sdk_is_read_only_on_an_amd_pc_with_the_sdk_elevated_and_its_driver() {
    assert_eq!(diagnose(&ready()), Ok(PathBuf::from(r"C:\AMD\SDK")));
    assert_eq!(diagnose(&Probe { amd: false, ..ready() }), Err(NOT_AMD));
    assert_eq!(diagnose(&Probe { sdk: None, admin: false, ..ready() }), Err(NEEDS_SDK), "the add-on comes first");
    assert_eq!(diagnose(&Probe { virtual_machine: true, ..ready() }), Err(VIRTUAL_MACHINE));
    assert_eq!(diagnose(&Probe { admin: false, driver_running: false, ..ready() }), Err(NEEDS_ADMIN));
    assert_eq!(diagnose(&Probe { driver_running: false, ..ready() }), Err(DRIVER_STOPPED));
}

#[test]
fn an_sdk_older_than_3_1_or_without_a_version_is_too_old() {
    assert_eq!(diagnose(&Probe { version: Some([2, 6, 0, 1000]), admin: false, ..ready() }), Err(SDK_TOO_OLD), "before administrator");
    assert_eq!(diagnose(&Probe { version: Some([3, 0, 1, 4971]), ..ready() }), Err(SDK_TOO_OLD));
    assert_eq!(diagnose(&Probe { version: None, ..ready() }), Err(SDK_TOO_OLD));
    assert!(diagnose(&Probe { version: Some([3, 2, 0, 0]), ..ready() }).is_ok());
    assert!(diagnose(&Probe { version: Some([4, 0, 0, 0]), ..ready() }).is_ok());
}

#[test]
fn a_vm_is_told_by_its_bios() {
    assert!(looks_virtual("VMware, Inc. VMware7,1"));
    assert!(looks_virtual("Microsoft Corporation Virtual Machine"));
    assert!(!looks_virtual("Micro-Star International Co., Ltd. MS-7D75"));
}

#[test]
fn the_raw_struct_has_the_layout_of_the_sdk_3_1_x64_header() {
    use std::mem::{offset_of, size_of};
    assert_eq!(size_of::<RawFreqData>(), 40);
    assert_eq!(size_of::<RawCpuParameters>(), 192);
    assert_eq!(offset_of!(RawCpuParameters, freq_data), 8);
    assert_eq!(offset_of!(RawCpuParameters, soc_voltage), 64);
    assert_eq!(offset_of!(RawCpuParameters, temperature), 72);
    assert_eq!(offset_of!(RawCpuParameters, avg_core_voltage), 80);
    assert_eq!(offset_of!(RawCpuParameters, ppt_limit), 104);
    assert_eq!(offset_of!(RawCpuParameters, ppt_value), 108);
    assert_eq!(offset_of!(RawCpuParameters, fclk_p0_freq), 140);
    assert_eq!(offset_of!(RawCpuParameters, vddcr_vdd_power), 164);
    assert_eq!(offset_of!(RawCpuParameters, vddcr_soc_power), 168);
    assert_eq!(offset_of!(RawCpuParameters, edc_value_ccd), 184);
}

/// A sample answer of a Ryzen 5 7600X under load.
fn sample() -> RawCpuParameters {
    RawCpuParameters {
        temperature: 71.5,
        avg_core_voltage: 1.25,
        peak_core_voltage: 1.35,
        soc_voltage: 1.05,
        ppt_limit: 142.0,
        ppt_value: 88.0,
        vddcr_vdd_power: 60.5,
        vddcr_soc_power: 9.25,
        fclk_p0_freq: 2000.0,
        ..RawCpuParameters::default()
    }
}

fn text(rows: &[Reading], id: &str) -> String {
    rows.iter().find(|r| r.id == id).unwrap_or_else(|| panic!("no {id}")).text()
}

#[test]
fn a_successful_sdk_answer_fills_every_ryzen_row() {
    let p = answer(0, &sample()).unwrap();
    let rows = readings(Ok(&p), "AMD Ryzen 5 7600X 6-Core Processor", Instant::now());
    assert_eq!(text(&rows, "cpu.package.temperature_c"), "71.5 °C");
    assert_eq!(text(&rows, "cpu.fabric.frequency_hz"), "2.00 GHz");
    assert_eq!(text(&rows, "cpu.package.power_w"), "88.0 W");
    assert_eq!(text(&rows, "cpu.package.cores_power_w"), "60.5 W");
    assert_eq!(text(&rows, "cpu.soc.power_w"), "9.2 W");
    assert_eq!(text(&rows, "cpu.power.ppt_limit_w"), "142.0 W");
    assert_eq!(text(&rows, "cpu.voltage.core_v"), "1.250 V");
    assert_eq!(text(&rows, "cpu.voltage.soc_v"), "1.050 V");
    assert_eq!(text(&rows, "pc.power.soc_w"), "9.2 W", "fills This PC › Powers › SoC");
    assert!(rows.iter().all(|r| r.source == SOURCE));
    assert!(rows.iter().filter(|r| r.id.starts_with("cpu.")).all(|r| r.device.name == "AMD Ryzen 5 7600X 6-Core Processor"), "merges under the CPU device");
}

#[test]
fn an_all_zero_answer_greys_every_row_with_zeros() {
    let p = answer(0, &RawCpuParameters::default()).unwrap();
    let rows = readings(Ok(&p), "AMD", Instant::now());
    assert_eq!(rows.len(), 8, "no This PC SoC row without a value");
    assert!(rows.iter().all(|r| r.value.is_none() && r.text() == "AMD's SDK reports zero"));
}

#[test]
fn negative_or_not_a_number_values_are_unavailable_too() {
    let raw = RawCpuParameters { temperature: f64::NAN, ppt_value: -3.0, soc_voltage: f64::INFINITY, ..sample() };
    let rows = readings(Ok(&parameters(&raw)), "AMD", Instant::now());
    assert_eq!(text(&rows, "cpu.package.temperature_c"), ZEROS);
    assert_eq!(text(&rows, "cpu.package.power_w"), ZEROS);
    assert_eq!(text(&rows, "cpu.voltage.soc_v"), ZEROS);
    assert_eq!(text(&rows, "cpu.voltage.core_v"), "1.250 V");
}

#[test]
fn each_sdk_failure_has_its_reason() {
    assert_eq!(answer(4, &sample()), Err("AMD's SDK does not support this processor"));
    assert_eq!(answer(-1, &sample()), Err("AMD's SDK could not read the processor"));
    assert_eq!(answer(1, &sample()), Err(SDK_READ_FAILED));
    assert_eq!(failure_reason(Failure::NotLoaded), "AMD's SDK did not start");
    assert_eq!(failure_reason(Failure::InitRefused), SDK_DID_NOT_START);
    assert_eq!(failure_reason(Failure::NoEntryPoint), SDK_TOO_OLD, "the 2023 SDK has no extern \"C\" GetPlatform");
    assert_eq!(failure_reason(Failure::NoCpu), "AMD's SDK found no processor");
}

struct Fixed {
    answer: Option<CpuParameters>,
    calls: std::rc::Rc<std::cell::Cell<u32>>,
    dropped: std::rc::Rc<std::cell::Cell<bool>>,
}
impl Sdk for Fixed {
    fn cpu_parameters(&mut self) -> Result<CpuParameters, String> {
        self.calls.set(self.calls.get() + 1);
        self.answer.ok_or_else(|| SDK_READ_FAILED.to_string())
    }
}
impl Drop for Fixed {
    fn drop(&mut self) {
        self.dropped.set(true);
    }
}

thread_local! {
    static FAKE: std::cell::RefCell<Option<Fixed>> = const { std::cell::RefCell::new(None) };
}

/// A provider whose loader hands out `answer` (`None` = the SDK fails
/// each read); returns the call counter and the dropped flag.
fn provider(probe: Probe, answer: Option<CpuParameters>) -> (RyzenMaster, std::rc::Rc<std::cell::Cell<u32>>, std::rc::Rc<std::cell::Cell<bool>>) {
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let dropped = std::rc::Rc::new(std::cell::Cell::new(false));
    FAKE.with(|f| *f.borrow_mut() = Some(Fixed { answer, calls: calls.clone(), dropped: dropped.clone() }));
    let loader: Loader = |_| Ok(Box::new(FAKE.with(|f| f.borrow_mut().take()).expect("loaded once")));
    (RyzenMaster { probe, name: "AMD Ryzen 5 7600X 6-Core Processor".into(), loader, sdk: None, last: None }, calls, dropped)
}

#[test]
fn with_the_sdk_ready_the_ryzen_rows_have_values() {
    let (mut p, _, _) = provider(ready(), Some(parameters(&sample())));
    assert_eq!(p.availability(), Ok(()));
    let rows = p.read(Instant::now());
    assert_eq!(text(&rows, "cpu.package.temperature_c"), "71.5 °C");
    assert_eq!(text(&rows, "cpu.package.power_w"), "88.0 W");
}

#[test]
fn the_sdk_is_called_at_most_once_a_second() {
    let (mut p, calls, _) = provider(ready(), Some(parameters(&sample())));
    p.availability().unwrap();
    let t0 = Instant::now();
    p.read(t0);
    let again = p.read(t0 + Duration::from_millis(500));
    assert_eq!(calls.get(), 1, "half a second later: the last answer again");
    assert_eq!(text(&again, "cpu.package.power_w"), "88.0 W");
    assert_eq!(again[0].at, t0 + Duration::from_millis(500), "dated now");
    p.read(t0 + Duration::from_millis(1000));
    assert_eq!(calls.get(), 2);
}

#[test]
fn an_sdk_read_failure_greys_every_row_with_its_reason() {
    let (mut p, _, _) = provider(ready(), None);
    p.availability().unwrap();
    assert!(p.read(Instant::now()).iter().all(|r| r.text() == SDK_READ_FAILED));
}

#[test]
fn the_sdk_is_released_when_the_provider_stops() {
    let (mut p, _, dropped) = provider(ready(), Some(parameters(&sample())));
    p.availability().unwrap();
    assert!(!dropped.get());
    drop(p);
    assert!(dropped.get(), "UnInit and FreeLibrary run in the SDK's Drop");
}

#[test]
fn the_sdk_is_not_loaded_unless_its_probe_passes() {
    for probe in [Probe { sdk: None, ..ready() }, Probe { admin: false, ..ready() }, Probe { version: Some([3, 0, 0, 0]), ..ready() }] {
        let (mut p, _, _) = provider(probe.clone(), None);
        assert!(p.availability().is_err(), "{probe:?}");
        assert!(p.sdk.is_none(), "{probe:?}");
        assert!(FAKE.with(|f| f.borrow().is_some()), "the loader was not called: {probe:?}");
    }
}

#[test]
fn without_the_sdk_every_ryzen_row_needs_amds_add_on_and_the_band_offers_it() {
    let (mut p, _, _) = provider(Probe { sdk: None, version: None, ..ready() }, None);
    let why = p.availability().unwrap_err();
    assert_eq!(why, NEEDS_SDK);
    let rows = p.unavailable_readings(&why, Instant::now());
    assert_eq!(rows.len(), 8);
    assert!(rows.iter().all(|r| r.value.is_none() && r.unavailable.as_deref() == Some(NEEDS_SDK)));
    assert!(rows.iter().all(|r| r.id != "pc.power.soc_w"), "Energy Meter's own reason stays on This PC");
    let sources = vec![crate::sensors::model::SourceStatus { name: SOURCE, problem: Some(why) }];
    let frame = crate::sensors::Frame::build(1, &[rows], sources);
    let n = crate::addons::power_freq::notice::notice(&frame, false).expect("a band");
    assert!(n.get_addon && !n.restart);
}

#[test]
fn without_administrator_every_ryzen_row_says_so_and_the_band_offers_a_restart() {
    let (mut p, _, _) = provider(Probe { admin: false, ..ready() }, None);
    let why = p.availability().unwrap_err();
    assert_eq!(why, NEEDS_ADMIN);
    let rows = p.unavailable_readings(&why, Instant::now());
    assert!(rows.iter().all(|r| r.text() == NEEDS_ADMIN));
    let sources = vec![crate::sensors::model::SourceStatus { name: SOURCE, problem: Some(why) }];
    let frame = crate::sensors::Frame::build(1, &[rows], sources);
    let n = crate::addons::power_freq::notice::notice(&frame, false).expect("a band");
    assert!(n.restart && !n.get_addon);
}

#[test]
fn on_another_processor_there_is_no_ryzen_row() {
    let (mut p, _, _) = provider(Probe { amd: false, ..Probe::default() }, None);
    let why = p.availability().unwrap_err();
    assert_eq!(why, NOT_AMD);
    assert!(p.unavailable_readings(&why, Instant::now()).is_empty());
    assert!(!p.for_this_pc(), "an Intel PC does not list AMD's SDK");
    let (mut amd, _, _) = provider(Probe { amd: true, ..Probe::default() }, None);
    assert!(amd.for_this_pc(), "a Ryzen without the SDK still lists it, with how to get it");
}

/// A ready provider with this loader (the tests' loaders take a lease
/// on a session, as the real `sdk::load` does).
fn sharing(loader: Loader) -> RyzenMaster {
    RyzenMaster { probe: ready(), name: "AMD Ryzen 5 7600X 6-Core Processor".into(), loader, sdk: None, last: None }
}

#[test]
fn ryzen_overlapping_sessions_share_one_init() {
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    static SESSION: Session = Session::new();
    static INITS: AtomicU32 = AtomicU32::new(0);
    static UNINITS: AtomicU32 = AtomicU32::new(0);
    struct Counted;
    impl Sdk for Counted {
        fn cpu_parameters(&mut self) -> Result<CpuParameters, String> {
            Ok(parameters(&sample()))
        }
    }
    impl Drop for Counted {
        fn drop(&mut self) {
            UNINITS.fetch_add(1, SeqCst);
        }
    }
    let loader: Loader = |_| {
        SESSION
            .acquire(|| {
                INITS.fetch_add(1, SeqCst);
                Ok(Box::new(Counted))
            })
            .map(|lease| Box::new(lease) as Box<dyn Sdk>)
    };
    let (mut a, mut b) = (sharing(loader), sharing(loader));
    assert_eq!(a.availability(), Ok(()));
    assert_eq!(b.availability(), Ok(()));
    assert_eq!(INITS.load(SeqCst), 1, "one Init for the whole process");
    drop(a);
    assert_eq!(UNINITS.load(SeqCst), 0, "B still uses the SDK");
    let rows = b.read(Instant::now());
    assert_eq!(text(&rows, "cpu.package.power_w"), "88.0 W", "B still reads after A stopped");
    drop(b);
    assert_eq!(UNINITS.load(SeqCst), 1, "the last user closes the SDK, once");
    let mut c = sharing(loader);
    assert_eq!(c.availability(), Ok(()));
    assert_eq!(INITS.load(SeqCst), 2, "a later provider starts it again");
    drop(c);
    assert_eq!(UNINITS.load(SeqCst), 2);
}

#[test]
fn a_session_that_fails_to_start_holds_nothing() {
    static SESSION: Session = Session::new();
    let loader: Loader = |_| SESSION.acquire(|| Err(SDK_DID_NOT_START.to_string())).map(|lease| Box::new(lease) as Box<dyn Sdk>);
    let mut p = sharing(loader);
    assert_eq!(p.availability(), Err(SDK_DID_NOT_START.to_string()));
    assert!(p.sdk.is_none());
    assert_eq!(SESSION.lock().count, 0);
    assert!(SESSION.lock().sdk.is_none());
}

#[test]
fn service_new_run_while_old_worker_mid_read() {
    use crate::sensors::service::{Factory, SensorService};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::Condvar;
    static SESSION: Session = Session::new();
    /// SDK sessions started and not closed yet, and the most at once.
    static LIVE: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    /// Reads begun (each then waits for a permit).
    static READS: AtomicUsize = AtomicUsize::new(0);
    static PERMITS: Mutex<usize> = Mutex::new(0);
    static GATE: Condvar = Condvar::new();
    struct GatedSdk;
    impl Sdk for GatedSdk {
        fn cpu_parameters(&mut self) -> Result<CpuParameters, String> {
            READS.fetch_add(1, SeqCst);
            let permits = PERMITS.lock().unwrap();
            let mut permits = GATE.wait_while(permits, |n| *n == 0).unwrap();
            *permits -= 1;
            Ok(parameters(&sample()))
        }
    }
    impl Drop for GatedSdk {
        fn drop(&mut self) {
            LIVE.fetch_sub(1, SeqCst);
        }
    }
    fn permit(n: usize) {
        *PERMITS.lock().unwrap() += n;
        GATE.notify_all();
    }
    fn until(what: &str, cond: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !cond() {
            assert!(Instant::now() < end, "timed out waiting: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let loader: Loader = |_| {
        SESSION
            .acquire(|| {
                let live = LIVE.fetch_add(1, SeqCst) + 1;
                MOST.fetch_max(live, SeqCst);
                Ok(Box::new(GatedSdk))
            })
            .map(|lease| Box::new(lease) as Box<dyn Sdk>)
    };
    let factory: Factory = Arc::new(move || Box::new(sharing(loader)) as Box<dyn Provider>);
    let service = SensorService::new(vec![factory]);
    let first = service.interest();
    until("the old worker is blocked mid-read", || READS.load(SeqCst) == 1);
    drop(first);
    let second = service.interest();
    until("the new run's worker took the SDK", || SESSION.lock().count == 2 || MOST.load(SeqCst) > 1);
    assert_eq!(MOST.load(SeqCst), 1, "at most one SDK session initialised at a time");
    permit(1_000);
    until("the old worker ended", || service.threads() == 1);
    let frame = second.latest();
    assert!(frame.is_none_or(|f| f.reading("cpu.package.power_w").is_some()));
    assert_eq!(LIVE.load(SeqCst), 1, "the new run still holds the session");
    drop(second);
    until("every worker ended", || service.threads() == 0);
    assert_eq!(LIVE.load(SeqCst), 0, "the SDK closed when its last user stopped");
    assert_eq!(MOST.load(SeqCst), 1);
}

/// `GetDevice` slots 2 and 3 answering a device of this `GetType`
/// (`None` = null), every device with these cores.
#[derive(Default)]
struct FakeDevices {
    manager: bool,
    types: [Option<i32>; 2],
    cores: (i32, u32),
    uninits: u32,
    unloads: u32,
}

impl Devices for FakeDevices {
    type Device = usize;
    fn manager(&mut self) -> bool {
        self.manager
    }
    fn device(&mut self, slot: usize) -> Option<usize> {
        let i = MANAGER_GET_DEVICE.iter().position(|&s| s == slot).expect("a GetDevice slot");
        self.types[i].map(|_| slot)
    }
    fn device_type(&mut self, slot: usize) -> i32 {
        let i = MANAGER_GET_DEVICE.iter().position(|&s| s == slot).unwrap();
        self.types[i].unwrap()
    }
    fn core_count(&mut self, _: usize) -> (i32, u32) {
        self.cores
    }
    fn uninit(&mut self) {
        assert_eq!(self.unloads, 0, "UnInit before FreeLibrary");
        self.uninits += 1;
    }
    fn unload(&mut self) {
        self.unloads += 1;
    }
}

#[test]
fn get_device_falls_back_to_second_slot() {
    let mut d = FakeDevices { manager: true, types: [Some(1), Some(0)], cores: (0, 8), ..Default::default() };
    assert_eq!(find_cpu(&mut d), Ok(3), "slot 2 gave a BIOS device: the CPU of slot 3");
    assert_eq!((d.uninits, d.unloads), (0, 0), "a found CPU keeps the SDK open");
    let mut d = FakeDevices { manager: true, types: [Some(0), Some(0)], cores: (0, 8), ..Default::default() };
    assert_eq!(find_cpu(&mut d), Ok(2), "the first CPU");
    let mut d = FakeDevices { manager: true, types: [None, None], cores: (0, 8), ..Default::default() };
    assert_eq!(find_cpu(&mut d), Err(Failure::NoCpu));
    assert_eq!((d.uninits, d.unloads), (1, 1), "UnInit and FreeLibrary once each");
    let mut d = FakeDevices { manager: false, types: [Some(0), Some(0)], cores: (0, 8), ..Default::default() };
    assert_eq!(find_cpu(&mut d), Err(Failure::NoCpu), "no device manager");
    assert_eq!((d.uninits, d.unloads), (1, 1));
}

#[test]
fn implausible_core_count_is_no_cpu() {
    for cores in [(0, 0), (0, 257), (-1, 8), (4, 8)] {
        let mut d = FakeDevices { manager: true, types: [Some(0), None], cores, ..Default::default() };
        let got = find_cpu(&mut d);
        assert_eq!(got, Err(Failure::NoCpu), "{cores:?}");
        assert_eq!(failure_reason(got.unwrap_err()), SDK_NO_CPU);
        assert_eq!((d.uninits, d.unloads), (1, 1), "{cores:?}");
    }
    for cores in [(0, 1), (0, 256)] {
        let mut d = FakeDevices { manager: true, types: [Some(0), None], cores, ..Default::default() };
        assert_eq!(find_cpu(&mut d), Ok(2), "{cores:?}");
    }
}

/// This PC has no SDK: the real provider keeps working as before (no
/// DLL loaded, every Ryzen row grey with the reason the probe gives,
/// nothing on another processor).
#[test]
fn on_this_pc_without_the_sdk_the_real_provider_loads_nothing() {
    let mut p = RyzenMaster::new();
    if p.probe.sdk.is_some() {
        return; // the SDK is installed here: covered by the ignored test
    }
    let why = p.availability().unwrap_err();
    assert_eq!(why, if p.probe.amd { NEEDS_SDK } else { NOT_AMD });
    assert!(p.sdk.is_none());
    assert!(!imp::loaded(), "no SDK DLL mapped");
    let rows = p.unavailable_readings(&why, Instant::now());
    assert_eq!(rows.len(), if p.probe.amd { 8 } else { 0 });
    assert!(rows.iter().all(|r| r.unavailable.as_deref() == Some(why.as_str())));
}

#[test]
#[ignore = "reads this PC"]
fn reads_this_pcs_ryzen_sdk_state() {
    let mut p = RyzenMaster::new();
    println!("probe: {:?}", p.probe);
    println!("diagnose: {:?}", diagnose(&p.probe));
    let available = p.availability();
    println!("availability: {available:?}");
    let rows = match &available {
        Ok(()) => p.read(Instant::now()),
        Err(why) => p.unavailable_readings(why, Instant::now()),
    };
    for r in &rows {
        println!("    {:<14} {:<12} {}", r.device.name.chars().take(14).collect::<String>(), r.name, r.text());
    }
    println!("SDK DLL loaded while running: {}", imp::loaded());
    drop(p);
    println!("SDK DLL loaded after stop: {}", imp::loaded());
    assert!(!imp::loaded(), "no SDK library stays loaded after the add-on stops");
}
