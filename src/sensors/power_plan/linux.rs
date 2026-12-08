//! Linux: the power profile (power saving, balanced, performance) of the
//! system's power profile service, read and switched on the system bus
//! with `gdbus` through the process runner (each value its own argument,
//! no shell, a fixed C locale). The service is published as
//! `org.freedesktop.UPower.PowerProfiles`, and on older systems as
//! `net.hadess.PowerProfiles`. With no such service, nothing is shown.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::platform::{ProcessRunner, Ran, SystemRunner};
use crate::sensors::model::{Device, Group, Reading};

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "Power profile service";
/// The power profile is read here (when the service answers).
pub const READ_HERE: bool = true;
/// What decides the clocks: the kernel's CPU frequency scaling, whose
/// cpufreq files the CPU provider reads.
pub const FREQUENCY_DRIVER: &str = "Linux CPU frequency scaling (cpufreq)";

/// What the service says: the active profile, the profiles it offers and
/// why performance is held back (empty when it is not).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profiles {
    /// The active profile's name as the service gives it ("balanced").
    pub active: String,
    /// The profiles the service lists, in its order.
    pub offered: Vec<String>,
    /// The service's reason performance is held back ("lap-detected"); empty when it is not.
    pub degraded: String,
}

/// The active profile, the listed profiles and the held-back reason from
/// the output of `gdbus call ... Properties.GetAll`; `None` when the
/// answer names no active profile.
pub fn parse(text: &str) -> Option<Profiles> {
    let active = string_after(text, "'ActiveProfile': <")?;
    // Before version 0.9 the service gave the reason as PerformanceInhibited
    // (deprecated since, and empty); the current name is read first.
    let degraded = ["'PerformanceDegraded': <", "'PerformanceInhibited': <"].iter().filter_map(|key| string_after(text, key)).find(|r| !r.is_empty()).unwrap_or_default();
    // Only the "Profiles" list: the holds ("ActiveProfileHolds") name profiles too.
    let listed = list_after(text, "'Profiles': <[").unwrap_or_default();
    let mut offered = Vec::new();
    let mut rest = listed;
    while let Some(at) = rest.find("'Profile': <") {
        rest = &rest[at..];
        offered.extend(string_after(rest, "'Profile': <"));
        rest = &rest["'Profile': <".len()..];
    }
    Some(Profiles { active, offered, degraded })
}

/// The quoted string right after `key` in a GVariant text (`'balanced'`);
/// `None` when the key is missing or its string is not closed.
fn string_after(text: &str, key: &str) -> Option<String> {
    let rest = &text[text.find(key)? + key.len()..];
    let quote = rest.chars().next().filter(|c| *c == '\'' || *c == '"')?;
    let mut value = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => value.push(chars.next()?),
            c if c == quote => return Some(value),
            c => value.push(c),
        }
    }
    None
}

/// The text of the list that opens right before the end of `key`, up to
/// its closing bracket (brackets inside quoted strings do not count);
/// `None` when it is missing or not closed.
fn list_after<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let start = text.find(key)? + key.len();
    let (mut depth, mut quote, mut escaped) = (1u32, None, false);
    for (i, c) in text[start..].char_indices() {
        match (quote, c) {
            (Some(_), _) if escaped => escaped = false,
            (Some(_), '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '[') => depth += 1,
            (None, ']') => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..start + i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Where the service answered: its current bus name, or the earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// `org.freedesktop.UPower.PowerProfiles`.
    Current,
    /// `net.hadess.PowerProfiles`, the name older systems publish.
    Earlier,
}

/// The service that answered, and what it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub bus: Bus,
    pub profiles: Profiles,
}

/// Said when the service refused a switch.
pub const REFUSED: &str = "The system did not allow changing the power mode. Nothing was changed.";
/// Said when the service is gone during a switch.
pub const NO_SERVICE: &str = "This system has no power profile service.";
/// Said for a profile the service does not list (never launched).
pub const NOT_OFFERED: &str = "This system does not offer that power mode. Nothing was changed.";

/// The power profile service, read through `runner`: the current bus name
/// first, the earlier one when that has no answer; `None` when neither answers.
pub fn read_with(runner: &dyn ProcessRunner) -> Option<Service> {
    [Bus::Current, Bus::Earlier].into_iter().find_map(|bus| read_bus(runner, bus))
}

impl Bus {
    /// Its bus name, which is also the name of its interface.
    fn name(self) -> &'static str {
        match self {
            Bus::Current => "org.freedesktop.UPower.PowerProfiles",
            Bus::Earlier => "net.hadess.PowerProfiles",
        }
    }
    /// Its object path.
    fn path(self) -> &'static str {
        match self {
            Bus::Current => "/org/freedesktop/UPower/PowerProfiles",
            Bus::Earlier => "/net/hadess/PowerProfiles",
        }
    }
}

/// The service on `bus`, when it answers there.
fn read_bus(runner: &dyn ProcessRunner, bus: Bus) -> Option<Service> {
    let args = ["call", "--system", "--timeout", "2", "--dest", bus.name(), "--object-path", bus.path(), "--method", "org.freedesktop.DBus.Properties.GetAll", bus.name()];
    match gdbus(runner, &args) {
        (Ran::Exited(0), text) => parse(&text).map(|profiles| Service { bus, profiles }),
        _ => None,
    }
}

/// Runs `gdbus` with `args` in the fixed locale: how it ended and what it wrote.
fn gdbus(runner: &dyn ProcessRunner, args: &[&str]) -> (Ran, String) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("upcm-gdbus-{}-{n}.txt", std::process::id()));
    let ran = runner.run_untranslated("gdbus", args, &file, &AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    (ran, text)
}

/// Switches to `profile` on the bus that answered, then reads the service
/// again there: the profile it then reports, or why nothing changed. A
/// profile the service does not list is never asked for.
pub fn switch_with(runner: &dyn ProcessRunner, service: &Service, profile: &str) -> Result<Service, String> {
    if !service.profiles.offered.iter().any(|p| p == profile) {
        return Err(NOT_OFFERED.into());
    }
    let bus = service.bus;
    let value = format!("<'{profile}'>");
    let args = ["call", "--system", "--dest", bus.name(), "--object-path", bus.path(), "--method", "org.freedesktop.DBus.Properties.Set", bus.name(), "ActiveProfile", &value];
    match gdbus(runner, &args) {
        (Ran::Exited(0), _) => read_bus(runner, bus).ok_or_else(|| NO_SERVICE.into()),
        (Ran::Exited(_), text) if NO_OWNER.iter().any(|e| text.contains(e)) => Err(NO_SERVICE.into()),
        (Ran::Exited(_), text) if DENIED.iter().any(|e| text.contains(e)) => Err(REFUSED.into()),
        (Ran::Exited(code), text) => Err(format!("Changing the power mode failed (gdbus exit code {code}): {}", text.lines().next().unwrap_or("").trim())),
        (Ran::NotStarted(why), _) => Err(format!("Changing the power mode failed: {why}")),
        (Ran::Stopped, _) => Err("Changing the power mode was stopped.".into()),
    }
}

/// The D-Bus errors of a name nobody owns.
const NO_OWNER: [&str; 2] = ["org.freedesktop.DBus.Error.ServiceUnknown", "org.freedesktop.DBus.Error.NameHasNoOwner"];
/// The D-Bus and polkit errors of a refused change.
const DENIED: [&str; 4] = ["org.freedesktop.DBus.Error.AccessDenied", "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired", "NotAuthorized", "PermissionDenied"];

/// The metric of the active power profile ("Power Profile").
pub const PROFILE: &str = "cpu.power.profile";
/// The metric of why performance is held back ("Performance Held Back").
pub const HELD_BACK: &str = "cpu.power.performance_held_back";

/// The words the app shows for a profile the service names.
pub fn profile_words(name: &str) -> String {
    match name {
        "power-saver" => "Power saving".into(),
        "balanced" => "Balanced".into(),
        "performance" => "Performance".into(),
        other => other.into(),
    }
}

/// The service's reasons performance is held back, in words (several are
/// separated by commas); a reason the app does not know is shown as given.
fn held_back_words(reasons: &str) -> String {
    let said: Vec<&str> = reasons
        .split(',')
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(|r| match r {
            "lap-detected" => "The computer is on a lap",
            "high-operating-temperature" => "The computer is too hot",
            other => other,
        })
        .collect();
    said.join("; ")
}

/// One read of the service for the processor `cpu`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileSample {
    pub cpu: String,
    /// `None` when the service did not answer: no rows.
    pub service: Option<Service>,
}

impl ProfileSample {
    /// The rows under CPU › General.
    pub fn readings(&self, at: Instant) -> Vec<Reading> {
        let Some(service) = &self.service else { return Vec::new() };
        let cpu = Device::cpu(&self.cpu);
        let words = |id: &str, name: &str, value: String| Reading::state(id, cpu.clone(), Group::General, name, SOURCE, at).with_text(Some(value), "");
        let mut rows = vec![
            words("cpu.power.frequency_driver", "Frequency Driver", FREQUENCY_DRIVER.into()),
            words(PROFILE, "Power Profile", profile_words(&service.profiles.active)),
        ];
        let held_back = held_back_words(&service.profiles.degraded);
        if !held_back.is_empty() {
            rows.push(words(HELD_BACK, "Performance Held Back", held_back));
        }
        rows
    }
}

/// How long an answer of the service is reused: a profile changed outside
/// the app shows within this time, and `gdbus` is not started on every sample.
const REREAD_AFTER: Duration = Duration::from_secs(3);

/// The last answer of the service on this PC, and when it came.
static LAST: Mutex<Option<(Instant, Option<Service>)>> = Mutex::new(None);

/// Whether the service answers on this PC (asked on the provider's thread).
pub fn availability() -> Result<(), String> {
    let service = read_with(&SystemRunner);
    remember(service.clone());
    service.map(|_| ()).ok_or_else(|| NO_SERVICE.into())
}

/// The service's last answer, without asking it again (safe on the UI thread).
pub fn current() -> Option<Service> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|(_, s)| s.clone())
}

/// Keeps `service` as the last answer (a switch's confirmed re-read).
pub fn remember(service: Option<Service>) {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), service));
}

/// The profile now (the service asked again at most every [`REREAD_AFTER`];
/// never while holding the last answer, so the UI thread is never kept waiting).
pub fn sample(cpu: &str) -> ProfileSample {
    let fresh = LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|(at, _)| at.elapsed() < REREAD_AFTER).map(|(_, s)| s.clone());
    let service = fresh.unwrap_or_else(|| {
        let service = read_with(&SystemRunner);
        remember(service.clone());
        service
    });
    ProfileSample { cpu: cpu.into(), service }
}

/// Tests elsewhere: answers of a made-up service offering power saving,
/// balanced and performance.
#[cfg(test)]
pub mod made_up {
    use super::{parse, Bus, Service};

    /// The service's `GetAll` answer with `active` as the active profile.
    pub fn answer(active: &str) -> String {
        format!("({{'ActiveProfile': <'{active}'>, 'PerformanceDegraded': <''>, 'Profiles': <[{{'Profile': <'power-saver'>}}, {{'Profile': <'balanced'>}}, {{'Profile': <'performance'>}}]>}},)\n")
    }

    /// The service on its current bus name with `active` as the active profile.
    pub fn service(active: &str) -> Service {
        Service { bus: Bus::Current, profiles: parse(&answer(active)).expect("a made-up answer") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `gdbus call --system ... GetAll` on a desktop (power-profiles-daemon 0.30).
    const GET_ALL: &str = "({'ActiveProfile': <'performance'>, 'PerformanceInhibited': <''>, 'PerformanceDegraded': <''>, 'Profiles': <[{'Profile': <'power-saver'>, 'CpuDriver': <'amd_pstate'>, 'PlatformDriver': <'placeholder'>, 'Driver': <'multiple'>}, {'Profile': <'balanced'>, 'CpuDriver': <'amd_pstate'>, 'PlatformDriver': <'placeholder'>, 'Driver': <'multiple'>}, {'Profile': <'performance'>, 'CpuDriver': <'amd_pstate'>, 'Driver': <'amd_pstate'>}]>, 'Actions': <['trickle_charge']>, 'ActiveProfileHolds': <@aa{sv} []>, 'Version': <'0.30'>, 'BatteryAware': <true>},)\n";

    /// A laptop with no performance profile, on a lap, while an
    /// application holds power saving.
    const LAPTOP: &str = "({'ActiveProfile': <'balanced'>, 'PerformanceDegraded': <'lap-detected'>, 'Profiles': <[{'Profile': <'power-saver'>, 'Driver': <'platform_profile'>}, {'Profile': <'balanced'>, 'Driver': <'platform_profile'>}]>, 'ActiveProfileHolds': <[{'ApplicationId': <'org.gnome.Settings'>, 'Profile': <'performance'>, 'Reason': <'build'>}]>},)\n";

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_active_profile_the_listed_profiles_and_the_reason_are_read_from_gdbus() {
        let p = parse(GET_ALL).expect("an answer");
        assert_eq!(p, Profiles { active: "performance".into(), offered: names(&["power-saver", "balanced", "performance"]), degraded: String::new() });
        let laptop = parse(LAPTOP).expect("an answer");
        assert_eq!(laptop.active, "balanced");
        assert_eq!(laptop.offered, names(&["power-saver", "balanced"]), "a hold's profile is not a listed profile");
        assert_eq!(laptop.degraded, "lap-detected");
    }

    #[test]
    fn the_older_name_of_the_held_back_reason_is_read_the_same() {
        // power-profiles-daemon before 0.9 (net.hadess.PowerProfiles) gave
        // the reason as PerformanceInhibited, deprecated since.
        let older = "({'ActiveProfile': <'balanced'>, 'PerformanceInhibited': <'lap-detected'>, 'Profiles': <[{'Profile': <'power-saver'>}, {'Profile': <'balanced'>}, {'Profile': <'performance'>}]>},)\n";
        assert_eq!(parse(older).expect("an answer").degraded, "lap-detected");
        let both = "({'ActiveProfile': <'balanced'>, 'PerformanceInhibited': <''>, 'PerformanceDegraded': <'high-operating-temperature'>},)\n";
        assert_eq!(parse(both).expect("an answer").degraded, "high-operating-temperature", "the current name first");
        assert_eq!(parse(GET_ALL).expect("an answer").degraded, "", "both empty: not held back");
    }

    #[test]
    fn an_empty_or_malformed_answer_gives_no_profile() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("Error: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable"), None);
        assert_eq!(parse("({'ActiveProfile': <'balanced"), None, "cut short");
        assert_eq!(parse("({'Profiles': <[{'Profile': <'balanced'>}]>},)"), None, "no active profile");
    }

    use crate::platform::{Launch, RecordingRunner, When};

    const NOT_THERE: &str = "Error: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.UPower.PowerProfiles was not provided by any .service files\n";

    /// Each program run and its arguments, and whether it ran in the fixed locale.
    fn runs(runner: &RecordingRunner) -> Vec<(String, Vec<String>, bool)> {
        runner
            .launches()
            .into_iter()
            .map(|l| match l {
                Launch::Run { program, args, untranslated, .. } => (program, args, untranslated),
                other => panic!("only runs: {other:?}"),
            })
            .collect()
    }

    fn get_all(dest: &str, path: &str) -> Vec<String> {
        names(&["call", "--system", "--timeout", "2", "--dest", dest, "--object-path", path, "--method", "org.freedesktop.DBus.Properties.GetAll", dest])
    }

    fn current() -> Vec<String> {
        get_all("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles")
    }

    #[test]
    fn the_profile_is_read_from_the_current_bus_name_in_the_fixed_locale() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 0, GET_ALL);
        let s = read_with(&runner).expect("the service answers");
        assert_eq!((s.bus, s.profiles.active.as_str()), (Bus::Current, "performance"));
        assert_eq!(runs(&runner), vec![("gdbus".to_string(), current(), true)]);
    }

    #[test]
    fn the_earlier_bus_name_is_read_the_same_when_the_current_one_has_no_owner() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 1, NOT_THERE);
        runner.prepare(When::Nth(1), 0, LAPTOP);
        let s = read_with(&runner).expect("the earlier name answers");
        assert_eq!((s.bus, s.profiles.active.as_str()), (Bus::Earlier, "balanced"));
        let earlier = get_all("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles");
        assert_eq!(runs(&runner), vec![("gdbus".to_string(), current(), true), ("gdbus".to_string(), earlier, true)]);
    }

    #[test]
    fn no_service_gives_nothing() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 1, NOT_THERE);
        runner.prepare(When::Nth(1), 1, NOT_THERE);
        assert_eq!(read_with(&runner), None);
        assert_eq!(read_with(&RecordingRunner::default()), None, "gdbus missing");
    }

    fn service(bus: Bus, text: &str) -> Service {
        Service { bus, profiles: parse(text).unwrap() }
    }

    #[test]
    fn a_switch_sets_the_profile_as_its_own_argument_then_reads_again() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 0, "()\n");
        runner.prepare(When::Nth(1), 0, &GET_ALL.replace("'ActiveProfile': <'performance'>", "'ActiveProfile': <'power-saver'>"));
        let after = switch_with(&runner, &service(Bus::Current, GET_ALL), "power-saver").expect("switched");
        assert_eq!(after.profiles.active, "power-saver", "what the service reports after the switch");
        let set = names(&[
            "call", "--system", "--dest", "org.freedesktop.UPower.PowerProfiles", "--object-path", "/org/freedesktop/UPower/PowerProfiles",
            "--method", "org.freedesktop.DBus.Properties.Set", "org.freedesktop.UPower.PowerProfiles", "ActiveProfile", "<'power-saver'>",
        ]);
        assert_eq!(runs(&runner), vec![("gdbus".to_string(), set, true), ("gdbus".to_string(), current(), true)]);
    }

    #[test]
    fn a_switch_on_the_earlier_bus_name_sets_it_there() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 0, "()\n");
        runner.prepare(When::Nth(1), 0, LAPTOP.replace("'ActiveProfile': <'balanced'>", "'ActiveProfile': <'power-saver'>").as_str());
        let after = switch_with(&runner, &service(Bus::Earlier, LAPTOP), "power-saver").expect("switched");
        assert_eq!((after.bus, after.profiles.active.as_str()), (Bus::Earlier, "power-saver"));
        let first = &runs(&runner)[0].1;
        assert_eq!(&first[3..6], &names(&["net.hadess.PowerProfiles", "--object-path", "/net/hadess/PowerProfiles"])[..]);
        assert_eq!(&first[7..], &names(&["org.freedesktop.DBus.Properties.Set", "net.hadess.PowerProfiles", "ActiveProfile", "<'power-saver'>"])[..]);
        assert_eq!(runs(&runner)[1].1, get_all("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"), "read again where it answered");
    }

    #[test]
    fn only_listed_profiles_are_switched_to() {
        let runner = RecordingRunner::default();
        assert_eq!(switch_with(&runner, &service(Bus::Current, LAPTOP), "performance"), Err(NOT_OFFERED.to_string()));
        assert!(runner.launches().is_empty(), "nothing launched");
    }

    #[test]
    fn a_refusal_says_nothing_was_changed() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 1, "Error: GDBus.Error:org.freedesktop.DBus.Error.AccessDenied: Not authorized to perform operation\n");
        assert_eq!(switch_with(&runner, &service(Bus::Current, GET_ALL), "balanced"), Err(REFUSED.to_string()));
        assert_eq!(runs(&runner).len(), 1, "no retry, no read");
    }

    #[test]
    fn a_service_gone_during_a_switch_is_said() {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), 1, NOT_THERE);
        assert_eq!(switch_with(&runner, &service(Bus::Current, GET_ALL), "balanced"), Err(NO_SERVICE.to_string()));
        let other = RecordingRunner::default();
        other.prepare(When::Nth(0), 1, "Error: something else\n");
        let error = switch_with(&other, &service(Bus::Current, GET_ALL), "balanced").unwrap_err();
        assert!(error.contains("exit code 1"), "{error}");
    }

    fn frame(service: Option<Service>) -> crate::sensors::model::Frame {
        let s = ProfileSample { cpu: "CPU".into(), service };
        crate::sensors::model::Frame::build(1, &[s.readings(Instant::now())], Vec::new())
    }

    #[test]
    fn profile_names_map_to_the_shown_words() {
        assert_eq!(profile_words("power-saver"), "Power saving");
        assert_eq!(profile_words("balanced"), "Balanced");
        assert_eq!(profile_words("performance"), "Performance");
        assert_eq!(profile_words("quiet"), "quiet", "a name the app does not know is shown as given");
    }

    #[test]
    fn the_profile_shows_under_cpu_general_with_the_reason_performance_is_held_back() {
        let f = frame(Some(service(Bus::Current, GET_ALL)));
        let r = f.reading(PROFILE).expect("the Power Profile row");
        assert_eq!((r.name.as_str(), r.text(), r.source), ("Power Profile", "Performance".to_string(), SOURCE));
        assert!(f.reading(HELD_BACK).is_none(), "nothing held back: no row");
        assert_eq!(f.reading("cpu.power.frequency_driver").unwrap().text(), FREQUENCY_DRIVER);
        let held = frame(Some(service(Bus::Earlier, &LAPTOP.replace("lap-detected", "high-operating-temperature"))));
        assert_eq!(held.reading(HELD_BACK).map(|r| (r.name.clone(), r.text())), Some(("Performance Held Back".to_string(), "The computer is too hot".to_string())));
        let lap = frame(Some(service(Bus::Earlier, LAPTOP)));
        assert_eq!(lap.reading(HELD_BACK).unwrap().text(), "The computer is on a lap");
        let other = frame(Some(service(Bus::Earlier, &LAPTOP.replace("lap-detected", "some-new-reason"))));
        assert_eq!(other.reading(HELD_BACK).unwrap().text(), "some-new-reason", "the service's own words");
    }

    #[test]
    fn with_no_service_no_row_is_shown() {
        assert_eq!(frame(None).readings().count(), 0, "no empty or grey row");
    }

    #[test]
    fn the_provider_is_named_for_linux_and_left_out_without_the_service() {
        use crate::sensors::provider::Provider;
        let mut p = crate::sensors::power_plan::PowerPlan::new();
        assert_eq!(p.name(), "Power profile service");
        assert!(!p.for_this_pc(), "without the service it is not listed: no source, no row");
    }
}
