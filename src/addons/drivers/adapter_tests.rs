//! The listing adapter, through the add-on host with a fake adapter (#103).

use super::*;
use crate::addons::{until, AddonHost, Entry};
use crate::sampler::Snapshot;
use crate::settings::Settings;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// What a read answers, in order (the last answer repeats).
type Script<T> = Mutex<VecDeque<Result<Vec<T>, String>>>;

/// An adapter that answers from scripts and counts its calls.
struct Fake {
    devices: Script<DeviceDriver>,
    kernel: Script<KernelDriver>,
    devices_asked: AtomicUsize,
    kernel_asked: AtomicUsize,
    actions: fake::FakeActions,
}

fn next<T: Clone>(script: &Script<T>) -> Result<Vec<T>, String> {
    let mut script = script.lock().unwrap();
    if script.len() > 1 {
        script.pop_front().unwrap()
    } else {
        script.front().cloned().unwrap_or_else(|| Ok(Vec::new()))
    }
}

impl Fake {
    fn answering(devices: Vec<Result<Vec<DeviceDriver>, String>>, kernel: Vec<Result<Vec<KernelDriver>, String>>) -> Arc<Fake> {
        Arc::new(Fake {
            devices: Mutex::new(devices.into()),
            kernel: Mutex::new(kernel.into()),
            devices_asked: AtomicUsize::new(0),
            kernel_asked: AtomicUsize::new(0),
            actions: fake::FakeActions::default(),
        })
    }
    /// An adapter whose kernel list is empty.
    fn devices(devices: Vec<Result<Vec<DeviceDriver>, String>>) -> Arc<Fake> {
        Fake::answering(devices, vec![Ok(Vec::new())])
    }
    fn devices_asked(&self) -> usize {
        self.devices_asked.load(Ordering::SeqCst)
    }
    fn kernel_asked(&self) -> usize {
        self.kernel_asked.load(Ordering::SeqCst)
    }
}

impl DriversAdapter for Fake {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        self.devices_asked.fetch_add(1, Ordering::SeqCst);
        next(&self.devices)
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        self.kernel_asked.fetch_add(1, Ordering::SeqCst);
        next(&self.kernel)
    }
    fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
        crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
    }
    fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
        Err("this adapter does not read the driver store".into())
    }
    fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
        crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
    }
    fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
        crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    crate::addons::drivers::fake::fake_actions!(actions);
}

fn device(name: &str) -> DeviceDriver {
    DeviceDriver { instance_id: name.into(), name: name.into(), class: "Display".into(), provider: "Acme".into(), present: true, third_party: true, ..Default::default() }
}

fn host_with(adapter: &Arc<Fake>, section: serde_json::Value) -> (AddonHost, Arc<crate::platform::RecordingRunner>) {
    let adapter: Arc<dyn DriversAdapter> = adapter.clone();
    let entries = vec![Entry::Addon(Box::new(Drivers::with_adapter(adapter)))];
    AddonHost::for_tests_with(entries, &json!({ "drivers": section }))
}

fn on(adapter: &Arc<Fake>) -> AddonHost {
    host_with(adapter, json!({ "enabled": true })).0
}

/// Every text of one frame of the page, as the user sees it.
fn shown(host: &mut AddonHost) -> String {
    fn texts(shape: &egui::Shape, out: &mut String) {
        match shape {
            egui::Shape::Text(t) => {
                out.push_str(t.galley.text());
                out.push('\n');
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
            _ => {}
        }
    }
    let (settings, sample) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut text = String::new();
    // Two passes: the first one only sizes what the page lays out.
    for _ in 0..2 {
        text.clear();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                host.ui("drivers", ui, &mut PageContext::new(&settings, &sample));
            });
        });
        output.shapes.iter().for_each(|s| texts(&s.shape, &mut text));
    }
    text
}

#[test]
fn opening_the_page_reads_devices_and_kernel_drivers_once() {
    let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
    let mut host = on(&adapter);
    until("the row is shown", || shown(&mut host).contains("Alpha GPU"));
    shown(&mut host);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!((adapter.devices_asked(), adapter.kernel_asked()), (1, 1), "drawing the page again reads nothing more");
}

#[test]
fn the_tabs_follow_the_adapters_third_party_answer_not_the_makers_name() {
    // Apple's own on a Mac, Microsoft's dock a third-party one there.
    let rows = || vec![DeviceDriver { provider: "Apple".into(), third_party: false, ..device("Own Bus") }, DeviceDriver { provider: "Microsoft Corporation".into(), ..device("Surface Dock") }];
    let (mut hardware, _) = host_with(&Fake::devices(vec![Ok(rows())]), json!({ "enabled": true, "settings": { "scope": "hardware" } }));
    until("the third-party row is shown", || shown(&mut hardware).contains("Surface Dock"));
    assert!(!shown(&mut hardware).contains("Own Bus"), "the system's own device is not third party");
    let (mut builtin, _) = host_with(&Fake::devices(vec![Ok(rows())]), json!({ "enabled": true, "settings": { "scope": "builtin" } }));
    until("the built-in row is shown with its maker", || shown(&mut builtin).contains("Own Bus"));
    assert!(shown(&mut builtin).contains("Apple"), "its maker is shown");
    assert!(!shown(&mut builtin).contains("Surface Dock"));
}

#[test]
fn a_failed_device_read_shows_its_reason() {
    let adapter = Fake::devices(vec![Err("the listing broke".into())]);
    let mut host = on(&adapter);
    until("the failure is shown", || shown(&mut host).contains("the listing broke"));
    assert!(shown(&mut host).contains("Drivers could not be enumerated"));
}

#[test]
fn a_failed_device_read_drops_the_old_rows() {
    let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")]), Err("the listing broke".into())]);
    let mut host = on(&adapter);
    until("the first read is shown", || shown(&mut host).contains("Alpha GPU"));
    assert!(host.refresh("drivers"));
    until("the failure is shown", || shown(&mut host).contains("the listing broke"));
    assert!(!shown(&mut host).contains("Alpha GPU"), "the old rows are gone");
}

#[test]
fn a_successful_read_clears_the_error() {
    let adapter = Fake::devices(vec![Err("the listing broke".into()), Ok(vec![device("Beta NIC")])]);
    let mut host = on(&adapter);
    until("the failure is shown", || shown(&mut host).contains("the listing broke"));
    assert!(host.refresh("drivers"));
    until("the new rows are shown", || shown(&mut host).contains("Beta NIC"));
    let page = shown(&mut host);
    assert!(!page.contains("the listing broke") && !page.contains("could not be enumerated"), "the error is cleared: {page}");
}

#[test]
fn a_failed_kernel_read_shows_its_reason_on_the_kernel_tab() {
    let adapter = Fake::answering(vec![Ok(vec![device("Alpha GPU")])], vec![Err("the service manager refused".into())]);
    let (mut host, _) = host_with(&adapter, json!({ "enabled": true, "settings": { "scope": "kernel" } }));
    until("the failure is shown", || shown(&mut host).contains("the service manager refused"));
    assert!(shown(&mut host).contains("Drivers could not be enumerated"));
    assert_eq!(adapter.kernel_asked(), 1);
}

#[test]
fn an_adapter_that_answers_unavailable_shows_as_unavailable_and_never_as_an_empty_list() {
    // The add-on asks no availability facility: the adapter answers why.
    let unavailable = "Not available on this system.".to_string();
    let adapter = Fake::answering(vec![Err(unavailable.clone())], vec![Err(unavailable)]);
    let mut host = on(&adapter);
    until("the unavailable state is shown", || shown(&mut host).contains("Not available on this system."));
    let page = shown(&mut host);
    assert!(!page.contains("No drivers were reported"), "not an empty list: {page}");
    assert_eq!((adapter.devices_asked(), adapter.kernel_asked()), (1, 1), "the adapter is asked, and it answers");
}

#[test]
fn turned_off_refresh_asks_the_adapter_nothing() {
    let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
    let (mut host, _) = host_with(&adapter, json!({ "enabled": false }));
    assert!(!host.refresh("drivers"), "no page to refresh");
    assert_eq!(shown(&mut host), "", "nothing is drawn");
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!((adapter.devices_asked(), adapter.kernel_asked()), (0, 0));
}

#[test]
fn the_report_section_reads_the_devices_and_lists_only_the_ones_with_a_problem() {
    use crate::addons::ReportSection;
    let broken = DeviceDriver { problem: 28, ..device("Broken NIC") };
    let adapter: Arc<dyn DriversAdapter> = Fake::devices(vec![Ok(vec![broken, device("Alpha GPU")])]);
    let mut d = Drivers::with_adapter(adapter);
    d.start(&AddonContext::recording().0);
    assert_eq!(d.report_section(), crate::addons::report::Section::failed(REPORT_TITLE, REPORT_READING), "asked first, it starts reading");
    until("the devices are read", || d.report_section().failure.is_none());
    let section = d.report_section();
    assert_eq!(section.rows, [crate::addons::report::Row::plain("Broken NIC", problems::row_text(&DeviceDriver { problem: 28, ..device("Broken NIC") }))]);
}

#[test]
fn opening_every_tab_reads_with_normal_rights_and_launches_nothing() {
    let broken = DeviceDriver { problem: 28, ..device("Broken NIC") };
    let adapter = Fake::devices(vec![Ok(vec![broken, device("Alpha GPU")])]);
    for scope in ["hardware", "builtin", "problems", "kernel", "store", "filters"] {
        let (mut host, runner) = host_with(&adapter, json!({ "enabled": true, "settings": { "scope": scope } }));
        until("the page is drawn", || !shown(&mut host).is_empty());
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(runner.launches().is_empty(), "{scope}: no PowerShell, no elevation prompt: {:?}", runner.launches());
    }
}

#[test]
fn update_offers_are_matched_against_the_drivers_a_refresh_just_listed() {
    let installed = |version: &str| DeviceDriver { hardware_ids: vec![r"PCI\VEN_1".into()], version: version.into(), date: "2020-01-01".into(), ..device("Alpha GPU") };
    let adapter = Fake::devices(vec![Ok(vec![installed("1.0.0.0")]), Ok(vec![installed("2.0.0.0")])]);
    let offer = engine::DriverUpdate { id: "u1".into(), title: "Acme GPU (2.0.0.0)".into(), hardware_id: r"PCI\VEN_1".into(), date: "2024-01-01".into(), version: "2.0.0.0".into(), ..Default::default() };
    adapter.actions.answer_search(action::Search::Found(vec![offer]));
    let (mut host, _) = host_with(&adapter, json!({ "enabled": true, "settings": { "checkOnOpen": true } }));

    until("the offer is newer than the installed driver", || shown(&mut host).contains("New: 2.0.0.0"));

    assert!(host.refresh("drivers"));
    until("the refresh lists the driver the offer now equals", || !shown(&mut host).contains("New: 2.0.0.0"));
    let page = shown(&mut host);
    assert!(page.contains("Up to date"), "{page}");
    assert!(page.contains(&crate::i18n::tf(system::WORDS.updates.older_offer, &[("version", &"2.0.0.0")])), "{page}");
    assert_eq!(adapter.devices_asked(), 2);
}

/// An adapter whose security band answers `security`.
struct Secure(engine::SecurityReading);

impl DriversAdapter for Secure {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Ok(vec![device("Alpha GPU")])
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Ok(Vec::new())
    }
    fn security(&self) -> engine::SecurityReading {
        self.0.clone()
    }
    fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
        Err("this adapter does not read the driver store".into())
    }
    fn filters(&self) -> crate::addons::drivers::filters::FilterRead {
        crate::addons::drivers::filters::FilterRead::Failed("this adapter does not list filters".into())
    }
    fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
        crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    crate::addons::drivers::fake::fake_actions!();
}

fn secure_host(memory: engine::Reading, blocklist: engine::Reading) -> AddonHost {
    let adapter: Arc<dyn DriversAdapter> = Arc::new(Secure(engine::SecurityReading { kernel_isolation: memory, signing_policy: blocklist }));
    let entries = vec![Entry::Addon(Box::new(Drivers::with_adapter(adapter)))];
    AddonHost::for_tests_with(entries, &json!({ "drivers": { "enabled": true } })).0
}

#[cfg(target_os = "macos")]
#[test]
fn on_a_mac_the_security_strip_shows_sip_and_gatekeeper() {
    use engine::Reading::Value;
    let mut host = secure_host(Value(1), Value(0));
    until("the strip is read", || shown(&mut host).contains("Gatekeeper is off"));
    let page = shown(&mut host);
    assert!(page.contains("System Integrity Protection:") && page.contains("Gatekeeper:") && page.contains("Open Privacy & Security"), "{page}");
    assert!(!page.contains("Windows Security") && !page.contains("Memory integrity"), "{page}");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_security_strip_names_no_system_and_has_no_link() {
    use engine::Reading::Value;
    let mut host = secure_host(Value(1), Value(0));
    until("the strip is read", || shown(&mut host).contains("Kernel protection is off"));
    let page = shown(&mut host);
    assert!(page.contains("Driver signature checks:") && page.contains("Read-only: this page never changes them."), "{page}");
    // The strip only: the rest of the page's words are proven by the
    // headless check (src/app/system_words.rs).
    for other in ["Windows Security", "Memory integrity", "blocklist", "Open Privacy", "Gatekeeper"] {
        assert!(!page.contains(other), "no {other:?} on Linux: {page}");
    }
}

#[cfg(windows)]
#[test]
fn the_security_strip_shows_each_state_with_its_own_text() {
    use engine::Reading::{Failed, Value};
    let mut host = secure_host(Value(1), Value(0));
    until("the strip is read", || shown(&mut host).contains("The blocklist is off"));
    let page = shown(&mut host);
    assert!(page.contains("Security") && page.contains("Memory integrity:") && page.contains("On") && page.contains("Off"), "{page}");
    assert!(page.contains("The blocklist is off: Windows does not block known vulnerable drivers."), "{page}");
    assert!(page.contains("Open Windows Security") && page.contains("Read-only: change them in Windows Security."), "{page}");

    let mut host = secure_host(Failed("access is denied".into()), Failed("access is denied".into()));
    until("the unreadable strip is shown", || shown(&mut host).contains("could not be read"));
    let page = shown(&mut host);
    assert!(page.contains("Windows did not let us read these settings, so we do not guess."), "{page}");
    assert!(!page.contains("Memory integrity is off") && !page.contains("The blocklist is off"), "an unreadable value is never shown as off: {page}");

    // A missing value is filled in by the adapter (`windows_listing`), so
    // the band only ever shows a value or a failed read.
    let mut host = secure_host(windows_listing::memory_integrity_reading(None), Value(1));
    until("the missing memory integrity value is shown as off", || shown(&mut host).contains("Memory integrity is off"));
    let page = shown(&mut host);
    assert!(!page.contains("Not set") && !page.contains("could not be read"), "a missing value is off, as Windows Security shows it: {page}");
}

/// An adapter whose Filter Manager read answers `filters`.
struct Filtered(filters::FilterRead);

impl DriversAdapter for Filtered {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Ok(vec![device("Alpha GPU")])
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Ok(Vec::new())
    }
    fn filters(&self) -> filters::FilterRead {
        self.0.clone()
    }
    fn security(&self) -> crate::addons::drivers::engine::SecurityReading {
        crate::addons::drivers::engine::SecurityReading::unreadable("this adapter does not read the security settings")
    }
    fn store(&self) -> Result<Vec<crate::addons::drivers::store::StorePackage>, String> {
        Err("this adapter does not read the driver store".into())
    }
    fn signature(&self, _path: &str) -> crate::addons::drivers::signature::Signature {
        crate::addons::drivers::signature::Signature::CouldNotCheck("this adapter does not check signatures".into())
    }
    crate::addons::drivers::fake::fake_actions!();
}

fn filters_host(read: filters::FilterRead) -> AddonHost {
    let adapter: Arc<dyn DriversAdapter> = Arc::new(Filtered(read));
    let entries = vec![Entry::Addon(Box::new(Drivers::with_adapter(adapter)))];
    AddonHost::for_tests_with(entries, &json!({ "drivers": { "enabled": true, "settings": { "scope": "filters" } } })).0
}

#[test]
fn the_filter_drivers_tab_lists_name_altitude_instances_and_frame_and_has_no_action() {
    let list = vec![
        filters::FilterDriver { name: "WdFilter".into(), altitude: "328010".into(), instances: 5, frame: 0 },
        filters::FilterDriver { name: "bindflt".into(), altitude: "409800".into(), instances: 1, frame: 0 },
    ];
    let mut host = filters_host(filters::FilterRead::Filters(list));
    until("the filters are shown", || shown(&mut host).contains("WdFilter"));
    let page = shown(&mut host);
    for want in ["Filter drivers", "Filter\n", "Altitude", "Instances", "Frame", "bindflt", "409800", "328010", crate::i18n::t(filters::FILTERS_INTRO), crate::i18n::t(filters::FILTERS_READ_ONLY), crate::i18n::t(filters::FILTERS_SIDE)] {
        assert!(page.contains(want), "{want:?} in {page}");
    }
    assert!(!page.contains("Unload") && !page.contains("Alpha GPU"), "no action, and no device rows here: {page}");
}

#[test]
fn filters_that_need_administrator_rights_show_the_message_and_no_list() {
    let mut host = filters_host(filters::FilterRead::NeedsAdmin);
    until("the message is shown", || shown(&mut host).contains("Needs administrator rights to list filters."));
    assert!(!shown(&mut host).contains("Altitude"), "no table without a list");
}

#[test]
fn an_adapter_without_a_filter_read_says_the_filters_could_not_be_listed() {
    let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
    let (mut host, _) = host_with(&adapter, json!({ "enabled": true, "settings": { "scope": "filters" } }));
    until("the failure is shown", || shown(&mut host).contains("Filters could not be listed"));
    assert!(shown(&mut host).contains("this adapter does not list filters"));
}

#[test]
fn an_adapter_without_a_security_read_shows_it_as_unreadable() {
    let adapter = Fake::devices(vec![Ok(vec![device("Alpha GPU")])]);
    let mut host = on(&adapter);
    let unreadable = crate::i18n::t(engine::security_words().both_unreadable);
    until("the strip is shown", || shown(&mut host).contains(unreadable));
}

#[test]
fn the_security_link_opens_the_settings_page_of_this_system_and_nothing_else() {
    let (ctx, runner) = AddonContext::recording();
    let mut addon = Drivers::with_no_drivers();
    addon.start(&ctx);
    addon.page().unwrap().open_security_settings();
    // No link where the band has no settings page (Linux).
    let opened: Vec<_> = engine::security_words().link.map(|(_, to)| crate::platform::Launch::Open(to.into())).into_iter().collect();
    assert_eq!(runner.launches(), opened);
}
