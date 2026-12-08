use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::platform::{Launch, RecordingRunner, When};
use crate::sensors::disk::{DiskCounters, PROBE_OFF, SMART_SOURCE};
use crate::sensors::hwmon::fixture::Tree;
use crate::sensors::model::{Frame, Group, Reading};
use crate::sensors::provider::Provider;

/// An NVMe disk whose controller has its chip, a SATA disk with
/// drivetemp's chip and a SATA disk with none; pkexec and smartctl installed.
fn three_disks() -> Tree {
    Tree::empty()
        .file("sys/block/nvme0n1/device/model", "Samsung SSD 990 PRO 2TB")
        .file("sys/block/nvme0n1/size", "3907029168")
        .file("sys/block/nvme0n1/device/hwmon0/name", "nvme")
        .file("sys/block/nvme0n1/device/hwmon0/temp1_input", "41850")
        .file("sys/block/nvme0n1/device/hwmon0/temp1_label", "Composite")
        .file("sys/block/nvme0n1/device/hwmon0/temp2_input", "39850")
        .file("sys/block/nvme0n1/device/hwmon0/temp2_label", "Sensor 1")
        .file("sys/block/sda/device/model", "WDC WD40EFRX")
        .file("sys/block/sda/queue/rotational", "1")
        .file("sys/block/sda/device/hwmon/hwmon3/name", "drivetemp")
        .file("sys/block/sda/device/hwmon/hwmon3/temp1_input", "33000")
        .file("sys/block/sdb/device/model", "USB stick")
        .file("usr/bin/pkexec", "")
        .file("usr/sbin/smartctl", "")
}

fn requests() -> &'static AtomicU64 {
    Box::leak(Box::new(AtomicU64::new(0)))
}

fn provider(tree: &Tree, runner: &Arc<RecordingRunner>, requests: &'static AtomicU64) -> DiskCounters {
    DiskCounters::at(tree.root(), runner.clone(), requests)
}

fn frame(p: &mut DiskCounters) -> Frame {
    Frame::build(1, &[p.read(Instant::now())], Vec::new())
}

fn text(frame: &Frame, id: &str) -> String {
    frame.reading(id).unwrap_or_else(|| panic!("{id}")).text()
}

/// Reads until the health of `disk` is no longer `PROBE_OFF` (the probe runs on its own thread).
fn frame_after_probe(p: &mut DiskCounters, disk: u32) -> Frame {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let f = frame(p);
        if text(&f, &format!("disk{disk}.smart.health")) != PROBE_OFF {
            return f;
        }
        assert!(Instant::now() < end, "the probe did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

const NVME_JSON: &str = r#"{"smartctl":{"exit_status":0},"smart_status":{"passed":true},
"nvme_smart_health_information_log":{"critical_warning":0,"temperature":42,"available_spare":100,"available_spare_threshold":10,
"percentage_used":3,"data_units_read":30000000,"data_units_written":20000000,"host_reads":1000000,"host_writes":2000000,
"controller_busy_time":1500,"power_cycles":1234,"power_on_hours":12345,"unsafe_shutdowns":56,"media_errors":0,
"num_err_log_entries":7,"temperature_sensors":[42,47]}}"#;

const ATA_JSON: &str = r#"{"smartctl":{"exit_status":0},"ata_smart_attributes":{"revision":16,"table":[
{"id":5,"name":"Reallocated_Sector_Ct","value":100,"worst":100,"thresh":10,"raw":{"value":2,"string":"2"}},
{"id":9,"name":"Power_On_Hours","value":95,"worst":95,"thresh":0,"raw":{"value":12473,"string":"12473"}},
{"id":194,"name":"Temperature_Celsius","value":67,"worst":60,"thresh":0,"raw":{"value":171799347233,"string":"33 (Min/Max 20/40)"}}]}}"#;

#[test]
fn each_disk_shows_its_chips_temperatures_without_root() {
    let tree = three_disks();
    let runner = Arc::new(RecordingRunner::default());
    let f = frame(&mut provider(&tree, &runner, requests()));
    let temps: Vec<(String, String, Option<f64>, &str)> =
        f.readings().filter(|r| r.group == Group::Temperatures).map(|r: &Reading| (r.id.clone(), r.name.clone(), r.value, r.source)).collect();
    assert_eq!(
        temps,
        vec![
            ("disk0.temperature.composite_c".into(), "Composite".into(), Some(41.85), hwmon::SOURCE),
            ("disk0.temperature.sensor1_c".into(), "Sensor 1".into(), Some(39.85), hwmon::SOURCE),
            ("disk1.temperature.drive_c".into(), "Drive Temperature".into(), Some(33.0), hwmon::SOURCE),
            ("disk2.temperature.drive_c".into(), "Drive Temperature".into(), None, SMART_SOURCE),
        ],
        "the chip's rows replace the S.M.A.R.T. rows of the same temperature; a disk with no chip keeps its grey row"
    );
    assert_eq!(text(&f, "disk0.smart.health"), PROBE_OFF, "the health waits for the user's request");
    let rows = provider(&tree, &runner, requests()).read(Instant::now());
    let composite: Vec<&str> = rows.iter().filter(|r| r.id == "disk0.temperature.composite_c").map(|r| r.source).collect();
    assert_eq!(composite, vec![hwmon::SOURCE], "one row per temperature");
    assert!(runner.launches().is_empty(), "nothing runs as root at a sample");
}

#[test]
fn the_health_is_read_once_per_request_with_smartctl_through_pkexec() {
    let tree = three_disks();
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Arg("/dev/nvme0n1".into()), 0, NVME_JSON);
    runner.prepare(When::Arg("/dev/sda".into()), 0, ATA_JSON);
    runner.prepare(When::Arg("/dev/sdb".into()), 0, ATA_JSON);
    let asked = requests();
    let mut p = provider(&tree, &runner, asked);
    frame(&mut p);
    asked.fetch_add(1, Ordering::SeqCst);
    let f = frame_after_probe(&mut p, 2);
    let runs: Vec<(String, Vec<String>, bool)> = runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, untranslated, .. } => (program, args, untranslated),
            other => panic!("{other:?}"),
        })
        .collect();
    let run = |disk: &str| ("/usr/bin/pkexec".to_string(), vec!["/usr/sbin/smartctl".to_string(), "--json".into(), "--all".into(), format!("/dev/{disk}")], true);
    assert_eq!(runs, vec![run("nvme0n1"), run("sda"), run("sdb")], "full paths, fixed arguments, fixed locale");
    assert_eq!(text(&f, "disk0.smart.health"), "Healthy");
    assert_eq!(f.reading("disk0.smart.percentage_used").unwrap().value, Some(3.0));
    assert_eq!(f.reading("disk0.smart.power_on_hours").unwrap().value, Some(12345.0));
    assert_eq!(f.reading("disk0.temperature.composite_c").unwrap().value, Some(41.85), "the chip's temperature stays");
    assert_eq!(f.reading("disk0.temperature.sensor2_c").unwrap().value, Some(47.0), "a sensor the chip lacks comes from the health log");
    assert_eq!(text(&f, "disk1.smart.health"), "Healthy");
    assert_eq!(f.reading("disk1.smart.reallocated_sectors").unwrap().value, Some(2.0));
    assert_eq!(f.reading("disk2.temperature.drive_c").unwrap().value, Some(33.0), "the attribute's temperature for the disk with no chip");
    for _ in 0..3 {
        frame(&mut p);
    }
    assert_eq!(runner.launches().len(), 3, "never again without a new request");
}

#[test]
fn a_disk_status_bit_with_valid_output_still_shows_the_readings_and_words_the_status() {
    // smartctl's exit status is a bit mask: 64 (bit 6) says the disk's
    // error log holds errors, 4 (bit 2) a command failed; its JSON still
    // holds the readings.
    let tree = three_disks();
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Arg("/dev/nvme0n1".into()), 64 | 4, NVME_JSON);
    runner.prepare(When::Arg("/dev/sda".into()), 8, ATA_JSON);
    runner.prepare(When::Arg("/dev/sdb".into()), 0, ATA_JSON);
    let asked = requests();
    let mut p = provider(&tree, &runner, asked);
    asked.fetch_add(1, Ordering::SeqCst);
    let f = frame_after_probe(&mut p, 2);
    assert_eq!(f.reading("disk0.smart.power_on_hours").unwrap().value, Some(12345.0), "the readings are shown");
    assert_eq!(text(&f, "disk0.smart.health"), "Warning: the disk's error log holds errors");
    assert_eq!(f.reading("disk1.smart.reallocated_sectors").unwrap().value, Some(2.0));
    assert_eq!(text(&f, "disk1.smart.health"), "Warning: the disk reports that it is failing");
    assert_eq!(text(&f, "disk2.smart.health"), "Healthy", "no bit set: nothing added");
}

#[test]
fn a_disk_that_cannot_be_read_does_not_hide_the_others() {
    let tree = three_disks();
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Arg("/dev/nvme0n1".into()), 0, NVME_JSON);
    runner.prepare(When::Arg("/dev/sda".into()), 2, r#"{"smartctl":{"exit_status":2,"messages":[{"string":"Smartctl open device: /dev/sda failed: No such device","severity":"error"}]}}"#);
    runner.prepare(When::Arg("/dev/sdb".into()), 1, "not json");
    let asked = requests();
    let mut p = provider(&tree, &runner, asked);
    asked.fetch_add(1, Ordering::SeqCst);
    let f = frame_after_probe(&mut p, 2);
    assert_eq!(text(&f, "disk0.smart.health"), "Healthy");
    assert_eq!(text(&f, "disk1.smart.health"), "smartctl: Smartctl open device: /dev/sda failed: No such device");
    assert_eq!(text(&f, "disk2.smart.health"), "smartctl could not read the disk (exit code 1)");
    assert_eq!(f.reading("disk1.temperature.drive_c").unwrap().value, Some(33.0), "its temperature is still shown");
}

#[test]
fn a_closed_password_prompt_is_not_asked_again_for_the_other_disks() {
    let tree = three_disks();
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Arg("/dev/nvme0n1".into()), 126, "");
    let asked = requests();
    let mut p = provider(&tree, &runner, asked);
    asked.fetch_add(1, Ordering::SeqCst);
    let f = frame_after_probe(&mut p, 2);
    assert_eq!(runner.launches().len(), 1, "one prompt only");
    for n in 0..3 {
        assert_eq!(text(&f, &format!("disk{n}.smart.health")), PkexecRefusal::PromptClosed.words());
    }
}

#[test]
fn without_smartctl_the_health_rows_name_what_to_install() {
    let tree = three_disks();
    std::fs::remove_file(tree.path().join("usr/sbin/smartctl")).unwrap();
    let runner = Arc::new(RecordingRunner::default());
    let asked = requests();
    let mut p = provider(&tree, &runner, asked);
    asked.fetch_add(1, Ordering::SeqCst);
    let f = frame(&mut p);
    std::thread::sleep(Duration::from_millis(50));
    let f2 = frame(&mut p);
    for f in [&f, &f2] {
        assert_eq!(text(f, "disk0.smart.health"), SMARTCTL_MISSING);
        assert!(SMARTCTL_MISSING.contains("smartmontools"));
    }
    assert!(runner.launches().is_empty(), "nothing runs");
    assert_eq!(f.reading("disk0.temperature.composite_c").unwrap().value, Some(41.85), "the temperatures need no program");
}

#[test]
fn activity_and_speed_come_from_the_disk_tallies() {
    let line = |reads: u64, sectors_read: u64, writes: u64, sectors_written: u64, busy: u64| {
        format!("259 0 nvme0n1 {reads} 0 {sectors_read} 10 {writes} 0 {sectors_written} 10 0 {busy} 20\n   8 0 sda 1 0 8 1 1 0 8 1 0 2 2")
    };
    let tree = three_disks().file("proc/diskstats", &line(100, 1000, 50, 2000, 500));
    let runner = Arc::new(RecordingRunner::default());
    let mut p = provider(&tree, &runner, requests());
    let first = frame(&mut p);
    assert_eq!(first.reading("disk0.speed.read_bytes_per_sec").unwrap().value, None, "a rate needs a span");
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(tree.path().join("proc/diskstats"), line(200, 3000, 60, 2000, 500)).unwrap();
    let second = frame(&mut p);
    assert!(second.reading("disk0.speed.read_bytes_per_sec").unwrap().value.is_some_and(|v| v > 0.0));
    assert_eq!(second.reading("disk0.speed.write_bytes_per_sec").unwrap().value, Some(0.0));
    assert_eq!(second.reading("disk0.utilization.activity_percent").unwrap().value, Some(0.0), "not busy over the span");
}

#[test]
fn only_a_plain_kernel_disk_name_reaches_smartctl() {
    assert_eq!(smartctl_args("nvme0n1"), Some(["--json".into(), "--all".into(), "/dev/nvme0n1".into()]));
    assert_eq!(smartctl_args("../sda"), None);
    assert_eq!(smartctl_args("-a"), None);
    assert_eq!(smartctl_args(""), None);
}

#[test]
fn no_authentication_agent_is_told_apart_from_a_refusal() {
    let tree = three_disks();
    let runner = Arc::new(RecordingRunner::default());
    runner.prepare(When::Arg("/dev/nvme0n1".into()), 127, "Error executing command as another user: No authentication agent found.");
    let asked = requests();
    let mut p = provider(&tree, &runner, asked);
    asked.fetch_add(1, Ordering::SeqCst);
    let f = frame_after_probe(&mut p, 2);
    assert_eq!(text(&f, "disk0.smart.health"), PkexecRefusal::NoAgent.words());
    assert_eq!(runner.launches().len(), 1, "not asked again for the other disks");
}

#[test]
fn nixos_pkexec_wrapper_and_smartctl_in_its_system_profile_are_found() {
    let tree = Tree::empty().file("run/wrappers/bin/pkexec", "").file("run/current-system/sw/bin/smartctl", "");
    assert_eq!(smartctl_command(&tree.root()), Ok(vec!["/run/wrappers/bin/pkexec".to_string(), "/run/current-system/sw/bin/smartctl".into()]));
    assert_eq!(smartctl_command(&Tree::empty().root()), Err(SMARTCTL_MISSING.into()));
    let no_pkexec = Tree::empty().file("usr/sbin/smartctl", "");
    assert_eq!(smartctl_command(&no_pkexec.root()), Err(crate::platform::uninstaller::PKEXEC_MISSING.into()));
}
