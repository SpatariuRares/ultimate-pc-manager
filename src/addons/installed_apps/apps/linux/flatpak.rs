//! Flatpak: the apps and runtimes of the system installation and of the
//! user's own, read from the installation folders (spec #271, #277).

use super::*;

/// The apps and runtimes of the system and user installations under `root`;
/// `env` locates the user's installation. A missing installation lists
/// nothing.
pub fn apps(root: &FsRoot, env: &dyn Fn(&str) -> Option<String>) -> Vec<App> {
    let mut apps = installation(root, SYSTEM, false);
    if let Some(dir) = user_dir(env) {
        apps.extend(installation(root, &dir, true));
    }
    apps
}

/// Gives each Flatpak row the newer version its installation's remotes
/// offer, from the metadata Flatpak already fetched (no root, no
/// download); a newer commit of the same version is a "newer build".
/// Whether any installation could check.
pub fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    use crate::addons::package_manager::readiness::{ask, Answer};
    let mut checked = false;
    for (flag, user) in [("--system", false), ("--user", true)] {
        if !apps.iter().any(|a| a.source == Source::Flatpak && a.user_scope == user) {
            continue;
        }
        let stop = std::sync::atomic::AtomicBool::new(false);
        let Some(Answer::Exited(0, text)) = ask(ctx, "flatpak", &["remote-ls", "--updates", "--cached", flag, "--columns=ref,version"], &stop) else { continue };
        checked = true;
        // "app/org.mozilla.firefox/x86_64/stable\t134.0"
        let newer: Vec<(&str, &str)> = text.lines().filter_map(|l| l.split_once('\t').or(Some((l, ""))).map(|(r, v)| (r.trim(), v.trim()))).filter(|(r, _)| !r.is_empty()).collect();
        for a in apps.iter_mut().filter(|a| a.source == Source::Flatpak && a.user_scope == user) {
            let app_ref = format!("app/{}/", a.package);
            a.available = match newer.iter().find(|(r, _)| *r == a.package || r.starts_with(&app_ref)) {
                Some((_, "")) => "newer build".into(),
                Some((_, version)) => version.to_string(),
                None => String::new(),
            };
        }
    }
    checked
}

/// The system installation.
const SYSTEM: &str = "var/lib/flatpak";

/// The user's own installation: `FLATPAK_USER_DIR`, else `flatpak` in the
/// user's data folder (`XDG_DATA_HOME`, else `~/.local/share`).
fn user_dir(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    set("FLATPAK_USER_DIR")
        .or_else(|| set("XDG_DATA_HOME").map(|d| format!("{}/flatpak", d.trim_end_matches('/'))))
        .or_else(|| set("HOME").map(|h| format!("{}/.local/share/flatpak", h.trim_end_matches('/'))))
}

/// The rows of the installation `base`: each app's current deployment, and
/// every deployed runtime (one row per branch).
fn installation(root: &FsRoot, base: &str, user: bool) -> Vec<App> {
    let base = base.trim_start_matches('/');
    let mut apps = Vec::new();
    for kind in ["app", "runtime"] {
        for id in root.list_dir(&format!("{base}/{kind}")) {
            let mut deployed = deployments(root, &format!("{base}/{kind}/{id}"));
            if kind == "app" {
                deployed.truncate(1);
            }
            for (arch, branch) in deployed {
                let dir = format!("{base}/{kind}/{id}/{arch}/{branch}/active");
                if let Some(app) = row(root, &dir, kind == "app", &id, (&arch, &branch), user) {
                    apps.push(app);
                }
            }
        }
    }
    apps
}

/// The (arch, branch) pairs of `dir` (an app's or runtime's folder) that
/// have an active deployment; the one `current` points to first.
fn deployments(root: &FsRoot, dir: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for arch in root.list_dir(dir).into_iter().filter(|a| a != "current") {
        for branch in root.list_dir(&format!("{dir}/{arch}")) {
            if root.probe(&format!("{dir}/{arch}/{branch}/active/deploy")) {
                found.push((arch.clone(), branch));
            }
        }
    }
    // "current" is a link to "<arch>/<branch>".
    if let Ok(link) = std::fs::read_link(root.path(&format!("{dir}/current"))) {
        let link = link.to_string_lossy().into_owned();
        if let Some(i) = found.iter().position(|(a, b)| link == format!("{a}/{b}")) {
            let current = found.remove(i);
            found.insert(0, current);
        }
    }
    found
}

/// One deployment's row, from its `deploy` record.
fn row(root: &FsRoot, dir: &str, app: bool, id: &str, (arch, branch): (&str, &str), user: bool) -> Option<App> {
    let deploy = Deploy::parse(&std::fs::read(root.path(&format!("{dir}/deploy"))).ok()?)?;
    let scope = if user { "user" } else { "system" };
    let exported = [format!("/{dir}/export/share/applications")];
    let entry_name = || desktop_entries_in(root, &exported).find(|e| e.visible() && !e.name.is_empty()).map(|e| e.name);
    Some(App {
        key: if app { format!("flatpak\\{scope}\\{id}") } else { format!("flatpak\\{scope}\\{id}/{arch}/{branch}") },
        name: deploy.name.clone().or_else(entry_name).unwrap_or_else(|| id.to_string()),
        version: deploy.version.clone().unwrap_or_else(|| if app { String::new() } else { branch.to_string() }),
        publisher: deploy.origin,
        size_reported: deploy.size,
        installed: deploy.timestamp.map(ymd).unwrap_or_default(),
        source: Source::Flatpak,
        // What `flatpak uninstall` takes: an app's id, a runtime's full ref.
        package: if app { id.to_string() } else { format!("runtime/{id}/{arch}/{branch}") },
        user_scope: user,
        desktop_app: app,
        location: root.path(dir).to_string_lossy().into_owned(),
        ..Default::default()
    })
}

/// A deployment's `deploy` record: a GVariant of type `(ssasta{sv})`
/// holding the origin remote, the commit, the subpaths, the installed size
/// (big-endian) and metadata (appdata name and version, deploy time).
#[derive(Debug, Default)]
struct Deploy {
    origin: String,
    size: u64,
    name: Option<String>,
    version: Option<String>,
    timestamp: Option<i64>,
}

impl Deploy {
    fn parse(b: &[u8]) -> Option<Deploy> {
        // The tuple ends with the end offsets of its first three members
        // (the variable-size ones before the last), last first.
        let n = offset_size(b.len());
        let end_of = |i: usize| offset(b, b.len().checked_sub(n * (i + 1))?, n);
        let origin = c_string(b.get(..end_of(0)?)?)?;
        let size_at = align8(end_of(2)?);
        let size = u64::from_be_bytes(b.get(size_at..size_at + 8)?.try_into().ok()?);
        let mut deploy = Deploy { origin, size, ..Default::default() };
        let metadata = b.get(size_at + 8..b.len() - 3 * n).unwrap_or_default();
        for (key, signature, value) in dictionary(metadata) {
            match (key.as_str(), signature) {
                ("appdata-name", b"s") => deploy.name = c_string(value).filter(|s| !s.is_empty()),
                ("appdata-version", b"s") => deploy.version = c_string(value).filter(|s| !s.is_empty()),
                ("timestamp", b"t") => deploy.timestamp = value.try_into().ok().map(u64::from_le_bytes).map(|t| t as i64),
                _ => {}
            }
        }
        Some(deploy)
    }
}

/// The entries of an `a{sv}` array: key, value's type and value's bytes.
fn dictionary(b: &[u8]) -> Vec<(String, &[u8], &[u8])> {
    let mut entries = Vec::new();
    if b.is_empty() {
        return entries;
    }
    let n = offset_size(b.len());
    let Some(table) = b.len().checked_sub(n).and_then(|at| offset(b, at, n)) else { return entries };
    let mut start = 0;
    for at in (table..b.len()).step_by(n) {
        let Some(end) = offset(b, at, n) else { break };
        let Some(entry) = b.get(align8(start)..end) else { break };
        start = end;
        // {sv}: the key, the variant (8-aligned), the key's end offset.
        let k = offset_size(entry.len());
        let Some(key_end) = entry.len().checked_sub(k).and_then(|at| offset(entry, at, k)) else { continue };
        let (Some(key), Some(variant)) = (entry.get(..key_end).and_then(c_string), entry.get(align8(key_end)..entry.len() - k)) else { continue };
        // A variant: its value, a NUL, its type.
        let Some(nul) = variant.iter().rposition(|&c| c == 0) else { continue };
        entries.push((key, &variant[nul + 1..], &variant[..nul]));
    }
    entries
}

/// The size of a framing offset in a container of `len` bytes.
fn offset_size(len: usize) -> usize {
    match len {
        0..=0xff => 1,
        0x100..=0xffff => 2,
        0x1_0000..=0xffff_ffff => 4,
        _ => 8,
    }
}

/// The little-endian framing offset of `size` bytes at `at`.
fn offset(b: &[u8], at: usize, size: usize) -> Option<usize> {
    Some(b.get(at..at + size)?.iter().rev().fold(0usize, |v, &x| (v << 8) | x as usize))
}

fn align8(n: usize) -> usize {
    n.div_ceil(8) * 8
}

/// A NUL-terminated GVariant string.
fn c_string(b: &[u8]) -> Option<String> {
    std::str::from_utf8(b.strip_suffix(&[0])?).ok().map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    fn home(name: &str) -> Option<String> {
        (name == "HOME").then(|| "/home/me".to_string())
    }

    fn listed() -> Vec<App> {
        apps(&fixture("installed-flatpak"), &home)
    }

    fn row<'a>(apps: &'a [App], key: &str) -> &'a App {
        apps.iter().find(|a| a.key == key).unwrap_or_else(|| panic!("no row {key}: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>()))
    }

    #[test]
    fn an_app_in_both_installations_is_two_rows_with_their_scopes() {
        let apps = listed();
        let system = row(&apps, "flatpak\\system\\org.mozilla.firefox");
        let user = row(&apps, "flatpak\\user\\org.mozilla.firefox");
        let fields = |a: &App| (a.name.clone(), a.version.clone(), a.publisher.clone(), a.size_reported, a.installed.clone(), a.source, a.user_scope, a.package.clone(), a.desktop_app);
        assert_eq!(fields(system), ("Firefox".into(), "133.0".into(), "flathub".into(), 300_000_000, "2023-11-14".into(), Source::Flatpak, false, "org.mozilla.firefox".into(), true));
        assert_eq!(fields(user), ("Firefox".into(), "134.0b1".into(), "flathub-beta".into(), 310_000_000, "2024-06-01".into(), Source::Flatpak, true, "org.mozilla.firefox".into(), true));
    }

    #[test]
    fn runtimes_are_packages_not_desktop_apps() {
        let apps = listed();
        let platform = row(&apps, "flatpak\\system\\org.gnome.Platform/x86_64/46");
        assert_eq!((platform.name.as_str(), platform.version.as_str(), platform.desktop_app), ("GNOME Application Platform version 46", "46", false));
        assert_eq!(platform.package, "runtime/org.gnome.Platform/x86_64/46", "the ref flatpak removes");
        assert_eq!(platform.size_reported, 900_000_000);
    }

    #[test]
    fn an_app_without_appdata_is_named_after_its_exported_desktop_entry() {
        let apps = listed();
        let gimp = row(&apps, "flatpak\\system\\org.gimp.GIMP");
        assert_eq!((gimp.name.as_str(), gimp.version.as_str(), gimp.installed.as_str()), ("GNU Image Manipulation Program", "", "2024-01-01"));
        assert_eq!(apps.len(), 4, "a folder without a deployment is no row: {:?}", apps.iter().map(|a| &a.key).collect::<Vec<_>>());
    }

    #[test]
    fn open_location_opens_the_deployment_folder() {
        let apps = listed();
        let firefox = row(&apps, "flatpak\\user\\org.mozilla.firefox");
        let dir = fixture("installed-flatpak").path("home/me/.local/share/flatpak/app/org.mozilla.firefox/x86_64/stable/active");
        assert_eq!(firefox.folder(), Some(dir.to_string_lossy().into_owned()));
    }

    #[test]
    fn no_installation_lists_nothing() {
        assert!(apps(&fixture("installed-pacman"), &home).is_empty());
        assert!(apps(&fixture("installed-flatpak"), &|_| None).iter().all(|a| !a.user_scope), "no home: only the system installation");
    }

    fn flatpak_row(id: &str, name: &str, user: bool) -> App {
        let scope = if user { "user" } else { "system" };
        App { key: format!("flatpak\\{scope}\\{id}"), name: name.into(), package: id.into(), source: Source::Flatpak, user_scope: user, desktop_app: true, ..Default::default() }
    }

    /// The program and arguments of each command run.
    fn commands(runner: &crate::platform::RecordingRunner) -> Vec<Vec<String>> {
        runner
            .launches()
            .into_iter()
            .filter_map(|l| match l {
                crate::platform::Launch::Run { program, args, .. } => Some(std::iter::once(program).chain(args).collect()),
                _ => None,
            })
            .collect()
    }

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| s.to_string()).collect()
    }

    /// Runs `job` on the hub listing `apps` (read again as they are after
    /// it), `flatpak` answering `code` to the (two) commands with `arg`: the
    /// commands run and the message.
    fn job(apps: Vec<App>, arg: &str, code: i32, run: impl FnOnce(&Hub)) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let (ctx, runner) = AddonContext::recording();
        for _ in 0..2 {
            runner.prepare(crate::platform::When::Arg(arg.into()), code, "");
        }
        let listed = apps.clone();
        let hub = Hub::new(ctx).with_registry(move || listed.clone());
        hub.lock().apps = apps;
        run(&hub);
        crate::addons::until("the job ends", || hub.lock().busy.is_none() && !hub.running());
        let message = hub.lock().message.clone();
        (commands(&runner), message)
    }

    fn uninstall(apps: Vec<App>, keys: &[&str]) -> (Vec<Vec<String>>, Option<(String, bool)>) {
        let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        job(apps, "uninstall", 0, |hub| hub.uninstall(keys))
    }

    #[test]
    fn a_user_flatpak_is_uninstalled_without_pkexec_and_a_system_one_with_it() {
        let (commands, message) = uninstall(vec![flatpak_row("org.mozilla.firefox", "Firefox", true)], &["flatpak\\user\\org.mozilla.firefox"]);
        assert_eq!(commands[0], words(&["flatpak", "uninstall", "--user", "--noninteractive", "org.mozilla.firefox"]));
        assert_eq!(message, Some(("Firefox was uninstalled.".into(), false)));

        let (commands, _) = uninstall(vec![flatpak_row("org.mozilla.firefox", "Firefox", false)], &["flatpak\\system\\org.mozilla.firefox"]);
        assert_eq!(commands[0], words(&["pkexec", "flatpak", "uninstall", "--system", "--noninteractive", "org.mozilla.firefox"]));
    }

    #[test]
    fn ticked_flatpaks_of_one_scope_are_removed_in_one_command() {
        let apps = vec![flatpak_row("org.mozilla.firefox", "Firefox", false), flatpak_row("org.gimp.GIMP", "GIMP", false), flatpak_row("org.gnome.Maps", "Maps", true)];
        let (commands, _) = uninstall(apps, &["flatpak\\system\\org.mozilla.firefox", "flatpak\\system\\org.gimp.GIMP", "flatpak\\user\\org.gnome.Maps"]);
        let removals: Vec<_> = commands.iter().filter(|c| c.contains(&"uninstall".to_string())).collect();
        assert_eq!(removals, [&words(&["pkexec", "flatpak", "uninstall", "--system", "--noninteractive", "org.mozilla.firefox", "org.gimp.GIMP"]), &words(&["flatpak", "uninstall", "--user", "--noninteractive", "org.gnome.Maps"])]);
    }

    #[test]
    fn newer_flatpak_commits_come_from_already_fetched_metadata() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("--system".into()), 0, "app/org.mozilla.firefox/x86_64/stable\t134.0\nruntime/org.gnome.Platform/x86_64/46\t\n");
        runner.prepare(crate::platform::When::Arg("--user".into()), 0, "");
        let platform = App { key: "flatpak\\system\\org.gnome.Platform/x86_64/46".into(), package: "runtime/org.gnome.Platform/x86_64/46".into(), desktop_app: false, ..flatpak_row("", "GNOME Platform", false) };
        let mut apps = vec![flatpak_row("org.mozilla.firefox", "Firefox", false), flatpak_row("org.mozilla.firefox", "Firefox", true), flatpak_row("org.gimp.GIMP", "GIMP", false), platform];
        assert!(updates(&ctx, &mut apps), "Flatpak could check");
        let available: Vec<&str> = apps.iter().map(|a| a.available.as_str()).collect();
        assert_eq!(available, ["134.0", "", "", "newer build"], "the system row only; a runtime with no version still has an update");
        assert_eq!(
            commands(&runner),
            [words(&["flatpak", "remote-ls", "--updates", "--cached", "--system", "--columns=ref,version"]), words(&["flatpak", "remote-ls", "--updates", "--cached", "--user", "--columns=ref,version"])],
            "no pkexec, no download"
        );
    }

    #[test]
    fn without_flatpak_rows_or_the_command_nothing_is_checked() {
        let (ctx, runner) = AddonContext::recording();
        assert!(!updates(&ctx, &mut []));
        assert!(commands(&runner).is_empty());
        let mut apps = vec![flatpak_row("org.mozilla.firefox", "Firefox", false)];
        assert!(!updates(&ctx, &mut apps), "flatpak did not start");
    }

    #[test]
    fn updating_flatpaks_keeps_the_scope_rule() {
        let with_update = |id: &str, name: &str, user: bool| App { available: "2".into(), ..flatpak_row(id, name, user) };
        let apps = vec![with_update("org.mozilla.firefox", "Firefox", true), with_update("org.gimp.GIMP", "GIMP", false)];
        let (commands, message) = job(apps, "update", 0, |hub| hub.update(vec!["flatpak\\user\\org.mozilla.firefox".into(), "flatpak\\system\\org.gimp.GIMP".into()]));
        assert_eq!(commands[0], words(&["flatpak", "update", "--user", "--noninteractive", "org.mozilla.firefox"]));
        assert_eq!(commands[1], words(&["pkexec", "flatpak", "update", "--system", "--noninteractive", "org.gimp.GIMP"]));
        assert_eq!(message, Some(("Updated Firefox and GIMP.".into(), false)));
    }

    /// Reads this PC's Flatpak installations (read-only, no command).
    #[test]
    #[ignore]
    fn real_linux_lists_its_flatpaks() {
        let apps = apps(&FsRoot::system(), &|name| std::env::var(name).ok());
        for a in &apps {
            println!("{:<40} {:<14} {:<10} {:>12} {:<12} {:<6} {}", a.name, a.version, a.installed, a.size_reported, a.publisher, a.scope_label(), a.package);
        }
        assert!(!apps.is_empty(), "this test runs on a PC with Flatpak apps");
        assert!(apps.iter().all(|a| a.source == Source::Flatpak && !a.publisher.is_empty() && a.size_reported > 0));
    }
}
