//! Tests of the signature pass.

use super::*;
use crate::addons::until;
use std::sync::atomic::AtomicUsize;

/// An adapter of two kernel drivers and one device, whose signature
/// checks are counted and can be held.
struct KernelAdapter {
    kernel: Vec<KernelDriver>,
    devices: Vec<DeviceDriver>,
    checks: AtomicUsize,
    gate: Mutex<()>,
    verdict: fn(&str) -> Signature,
}

impl DriversAdapter for KernelAdapter {
    fn devices(&self) -> Result<Vec<DeviceDriver>, String> {
        Ok(self.devices.clone())
    }
    fn kernel(&self) -> Result<Vec<KernelDriver>, String> {
        Ok(self.kernel.clone())
    }
    fn signature(&self, path: &str) -> Signature {
        let _held = self.gate.lock().unwrap();
        self.checks.fetch_add(1, Ordering::SeqCst);
        (self.verdict)(path)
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
    crate::addons::drivers::fake::fake_actions!();
}

fn driver(service: &str, path: &str) -> KernelDriver {
    KernelDriver { service: service.into(), path: path.into(), ..Default::default() }
}

fn by_name(path: &str) -> Signature {
    if path.ends_with("bad.sys") {
        Signature::Unsigned
    } else if path.ends_with("camo.inf") {
        Signature::Signed { signer: "Reincubate Ltd".into() }
    } else {
        Signature::Whql { signer: crate::addons::drivers::signature::WHQL_PUBLISHER.into() }
    }
}

fn adapter(kernel: &[(&str, &str)], verdict: fn(&str) -> Signature) -> Arc<KernelAdapter> {
    Arc::new(KernelAdapter {
        kernel: kernel.iter().map(|(s, p)| driver(s, p)).collect(),
        devices: vec![DeviceDriver { inf: "camo.inf".into(), ..Default::default() }],
        checks: AtomicUsize::new(0),
        gate: Mutex::new(()),
        verdict,
    })
}

fn hub(adapter: &Arc<KernelAdapter>) -> Hub {
    let (ctx, _) = AddonContext::recording();
    Hub::new(ctx, adapter.clone())
}

fn settled(hub: &Hub) {
    until("the signature pass ends", || !hub.signing.running.load(Ordering::SeqCst));
}

#[test]
fn the_list_is_shown_before_the_signatures_are_known_and_they_arrive_later() {
    let r = adapter(&[("good", r"C:\d\good.sys"), ("bad", r"C:\d\bad.sys")], by_name);
    let hub = hub(&r);
    let held = r.gate.lock().unwrap();
    hub.refresh_now();
    assert_eq!(hub.lock().kernel.len(), 2, "the list is there");
    assert!(hub.lock().signatures.is_empty(), "no signature while the check is held");
    drop(held);
    until("the signatures arrive", || hub.lock().signatures.len() == 3);
    let st = hub.lock();
    assert!(matches!(st.signatures.of(r"C:\d\good.sys"), Some(Signature::Whql { .. })));
    assert_eq!(st.signatures.of(r"c:\d\BAD.sys"), Some(&Signature::Unsigned));
    let inf = st.devices[0].inf_path();
    assert!(matches!(st.signatures.of(&inf), Some(Signature::Signed { .. })), "a device's driver is its INF");
}

#[test]
fn a_file_is_checked_once_while_its_path_size_and_time_stay_the_same() {
    let dir = std::env::temp_dir().join(format!("upm-sig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("one.sys");
    std::fs::write(&file, b"v1").unwrap();
    let path = file.to_string_lossy().to_string();
    let r = adapter(&[("one", &path)], by_name);
    let hub = hub(&r);

    hub.refresh_now();
    settled(&hub);
    let first = r.checks.load(Ordering::SeqCst);
    assert_eq!(first, 2, "the driver and the device's INF");
    hub.refresh_now();
    settled(&hub);
    assert_eq!(r.checks.load(Ordering::SeqCst), first, "a second listing asks nothing again");

    std::fs::write(&file, b"version two").unwrap();
    hub.refresh_now();
    settled(&hub);
    assert_eq!(r.checks.load(Ordering::SeqCst), first + 1, "a changed file is checked again, the INF is not");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_failed_check_is_told_and_tried_again_on_the_next_listing() {
    let r = adapter(&[("busy", r"C:\d\busy.sys")], |p| if p.ends_with("busy.sys") { Signature::CouldNotCheck("in use".into()) } else { Signature::Unsigned });
    let hub = hub(&r);
    hub.refresh_now();
    settled(&hub);
    assert_eq!(hub.lock().signatures.of(r"C:\d\busy.sys"), Some(&Signature::CouldNotCheck("in use".into())));
    let before = r.checks.load(Ordering::SeqCst);
    hub.refresh_now();
    settled(&hub);
    assert_eq!(r.checks.load(Ordering::SeqCst), before + 1, "only the failed one is tried again");
}

#[test]
fn turning_the_add_on_off_ends_the_pass_and_starts_nothing() {
    let many: Vec<(String, String)> = (0..40).map(|i| (format!("s{i}"), format!(r"C:\d\s{i}.sys"))).collect();
    let pairs: Vec<(&str, &str)> = many.iter().map(|(s, p)| (s.as_str(), p.as_str())).collect();
    let r = adapter(&pairs, by_name);
    let hub = hub(&r);
    let held = r.gate.lock().unwrap();
    hub.refresh_now();
    until("the first check waits at the gate", || !hub.signing.running.load(Ordering::SeqCst) || r.checks.load(Ordering::SeqCst) == 0);
    hub.stop();
    drop(held);
    settled(&hub);
    let done = r.checks.load(Ordering::SeqCst);
    assert!(done <= 1, "at most the check under way ends, not the other {} files: {done}", pairs.len());
    assert!(hub.lock().signatures.is_empty(), "nothing is published once off");

    hub.refresh();
    hub.refresh_now();
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(r.checks.load(Ordering::SeqCst), done, "no new check starts while off");
    assert!(!hub.signing.running.load(Ordering::SeqCst));
}

#[test]
fn checking_signatures_runs_no_program_and_asks_for_no_elevation() {
    let r = adapter(&[("good", r"C:\d\good.sys")], by_name);
    let (ctx, runner) = AddonContext::recording();
    let hub = Hub::new(ctx, r.clone());
    hub.refresh_now();
    settled(&hub);
    assert_eq!(hub.lock().signatures.len(), 2);
    assert!(runner.launches().is_empty(), "WinVerifyTrust is called in the app: no PowerShell, no UAC");
}
