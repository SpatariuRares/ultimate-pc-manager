//! Linux: the snaps installed through snapd (spec #271, ticket #275).
//! snapd keeps its state in a database of its own, not in plain files, so
//! the list comes from `snap list`, run through the process runner.

use super::*;

/// snapd's own folder: where it is missing, snapd is not on the PC.
const SNAPD: &str = "var/lib/snapd";

/// Where snapd keeps each installed revision's file, `<name>_<rev>.snap`.
const SNAPS: &str = "var/lib/snapd/snaps";
/// Where snapd exports the snaps' desktop entries, `<name>_<app>.desktop`.
const DESKTOP: &str = "var/lib/snapd/desktop/applications";

/// The installed snaps; absent when snapd is not on the PC, a failure when
/// `snap` does not answer.
pub(super) fn read(reading: &Reading) -> Read {
    let root = reading.root;
    if !root.probe(SNAPD) {
        return Read::Absent;
    }
    let text = match query(reading.runner, "snap", &["list"]) {
        Ok(text) => text,
        Err(why) => return Read::failed(why),
    };
    let dirs = [DESKTOP.to_string()];
    let locales = name_locales(reading.env);
    let entries: Vec<DesktopEntry> = desktop_entries_in(root, &dirs).map(|e| e.localized(&locales)).collect();
    let mut apps = Vec::new();
    for (name, version, rev, publisher, notes) in rows(&text) {
        let prefix = format!("{DESKTOP}/{name}_");
        let entry = entries.iter().filter(|e| e.path.starts_with(&prefix)).find(|e| e.visible());
        // Bases, the core snaps, snapd and a device's kernel and gadget
        // run the other snaps; without a desktop entry they are packages.
        let system = notes.split(',').any(|n| matches!(n, "base" | "core" | "snapd" | "kernel" | "gadget"));
        let size = std::fs::metadata(root.path(&format!("{SNAPS}/{name}_{rev}.snap"))).map(|m| m.len()).unwrap_or(0);
        apps.push(App {
            key: Source::Snap.row_key(name),
            name: row_name(entry, name),
            desktop_app: entry.is_some() || !system,
            entry: entry_file(root, entry),
            version: version.to_string(),
            // "canonical✓" (verified), "snapcrafters✪" (starred), "mvo*"
            // (the same marks outside a UTF-8 terminal).
            publisher: publisher.trim_end_matches(['✓', '✪', '*']).to_string(),
            size_reported: size,
            source: Source::Snap,
            package: name.to_string(),
            ..Default::default()
        });
    }
    Read::all(apps)
}

/// The (name, version, revision, publisher, notes) of each line of a
/// `snap list` reply: the lines under its header (without snaps it prints
/// a sentence and no header).
fn rows(text: &str) -> impl Iterator<Item = (&str, &str, &str, &str, &str)> {
    text.lines().skip_while(|l| !l.starts_with("Name ")).skip(1).filter_map(|line| {
        let w: Vec<&str> = line.split_whitespace().collect();
        // Name Version Rev Tracking Publisher Notes; a snap installed from
        // a file tracks no channel and shows "-" there.
        (w.len() >= 6).then(|| (w[0], w[1], w[2], w[4], w[5]))
    })
}

/// Gives each snap row the newer version `snap refresh --list` reports
/// (asked without root; it changes nothing). Whether it could check.
pub(super) fn updates(ctx: &AddonContext, apps: &mut [App]) -> bool {
    let check = || {
        // Nothing newer: "All snaps up to date." and no table.
        let text = ctx_reply(ctx, "snap", &["refresh", "--list"], |code| code == 0).ok()?;
        let newer: HashMap<String, String> = text
            .lines()
            .skip_while(|l| !l.starts_with("Name "))
            .skip(1)
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                Some((w.next()?.to_string(), w.next()?.to_string()))
            })
            .collect();
        Some(newer)
    };
    give_newer(apps, |a| a.source == Source::Snap, check, |newer, a| newer.get(&a.package).cloned())
}

#[cfg(test)]
mod tests {
    use super::super::testing::{commands, hub_of, until_idle, words};
    use super::*;
    use crate::fs_root::fixture;

    /// `snap list` as snapd 2.61 prints it.
    const LIST: &str = "\
Name      Version        Rev    Tracking         Publisher     Notes
core22    20240111       1122   latest/stable    canonical✓    base
firefox   122.0-2        3779   latest/stable/…  mozilla✓      -
jq        1.5+dfsg-1     6      latest/stable    mvo*          -
snapd     2.61.1         20671  latest/stable    canonical✓    snapd
";

    /// The snaps of the `installed-snap` fixture, `snap list` answering `LIST`.
    fn listed() -> (Vec<App>, Vec<crate::platform::Launch>) {
        let (_, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("list".into()), 0, LIST);
        let apps = read_apps(&fixture("installed-snap"), &*runner).apps;
        (apps, runner.launches())
    }

    fn snap<'a>(apps: &'a [App], package: &str) -> &'a App {
        apps.iter().find(|a| a.package == package).unwrap_or_else(|| panic!("no row for {package}"))
    }

    #[test]
    fn the_snap_reader_lists_every_installed_snap_with_its_details() {
        let (apps, launches) = listed();
        assert!(
            matches!(&launches[..], [crate::platform::Launch::Run { program, args, .. }] if program == "snap" && args == &["list"]),
            "one `snap list`: {launches:?}"
        );
        assert_eq!(apps.len(), 4, "one row per snap");
        let firefox = snap(&apps, "firefox");
        assert_eq!(
            (firefox.key.as_str(), firefox.name.as_str(), firefox.version.as_str(), firefox.publisher.as_str(), firefox.size_reported, firefox.source, firefox.user_scope),
            ("snap\\firefox", "Firefox Web Browser", "122.0-2", "mozilla", 4096, Source::Snap, false),
            "named after its desktop entry, sized by its snap file"
        );
        let jq = snap(&apps, "jq");
        assert_eq!((jq.name.as_str(), jq.publisher.as_str(), jq.size_reported), ("jq", "mvo", 0), "no desktop entry, no snap file");
        assert!(apps.iter().all(|a| a.installed.is_empty()), "`snap list` reports no install date");
    }

    #[test]
    fn core_and_base_snaps_without_a_desktop_entry_are_packages_not_desktop_apps() {
        let (apps, _) = listed();
        let desktop = |package: &str| snap(&apps, package).desktop_app;
        assert!(desktop("firefox"), "a snap with a desktop entry");
        assert!(desktop("jq"), "an app snap without a desktop entry is still an app");
        assert!(!desktop("core22"), "a base: listed only in the all-packages view");
        assert!(!desktop("snapd"), "snapd itself");
        assert!(apps.iter().all(|a| a.source.is_store()), "snaps are under Store apps");
    }

    #[test]
    fn without_snapd_the_source_is_skipped_silently() {
        let runner = crate::platform::RecordingRunner::default();
        assert!(read_apps(&fixture("installed-pacman"), &runner).apps.iter().all(|a| a.source != Source::Snap));
        assert!(runner.launches().is_empty(), "no snapd folder: `snap` is not asked");
        // snapd's folder is there but `snap` does not start: nothing either.
        assert!(read_apps(&fixture("installed-snap"), &runner).apps.is_empty());
        let (_, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("list".into()), 0, "No snaps are installed yet. Try 'snap install hello-world'.\n");
        assert!(read_apps(&fixture("installed-snap"), &*runner).apps.is_empty(), "no snap installed");
    }

    fn snap_row(package: &str, name: &str) -> App {
        App { key: format!("snap\\{package}"), name: name.into(), package: package.into(), source: Source::Snap, desktop_app: true, ..Default::default() }
    }

    #[test]
    fn uninstalling_snaps_removes_them_with_snap_remove_in_one_command() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("remove".into()), 0, "firefox removed\njq removed\n");
        let hub = hub_of(ctx, vec![snap_row("firefox", "Firefox"), snap_row("jq", "jq")]);
        hub.uninstall(vec!["snap\\firefox".into(), "snap\\jq".into()]);
        until_idle(&hub);
        assert_eq!(commands(&runner)[0], words(&["/usr/bin/pkexec", "/usr/bin/snap", "remove", "--", "firefox", "jq"]));
        assert_eq!(hub.lock().message.clone(), Some(("2 of 2 applications were uninstalled.".into(), false)));
    }

    #[test]
    fn snap_refusing_a_removal_is_said_on_the_row() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("remove".into()), 1, "error: cannot remove \"core22\": snap \"core22\" is not removable: snap is being used by snap firefox.\n");
        let hub = hub_of(ctx, vec![snap_row("core22", "core22")]);
        hub.uninstall(vec!["snap\\core22".into()]);
        until_idle(&hub);
        let message = hub.lock().message.clone();
        assert_eq!(message, Some(("snap did not uninstall core22: cannot remove \"core22\": snap \"core22\" is not removable: snap is being used by snap firefox.".into(), true)));
        assert_eq!(hub.lock().apps.len(), 1, "the row stays");
    }

    #[test]
    fn newer_snaps_come_from_the_refresh_list_and_update_with_snap_refresh() {
        let (ctx, runner) = AddonContext::recording();
        let refresh_list = "Name     Version  Rev   Publisher  Notes\nfirefox  123.0-1  3800  mozilla✓   -\n";
        runner.prepare(crate::platform::When::Arg("--list".into()), 0, refresh_list);
        let hub = hub_of(ctx, vec![snap_row("firefox", "Firefox"), snap_row("jq", "jq")]);
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        {
            let st = hub.lock();
            let newer: Vec<(String, String)> = st.apps.iter().map(|a| (a.package.clone(), a.available.clone())).collect();
            assert_eq!(newer, [("firefox".to_string(), "123.0-1".to_string()), ("jq".to_string(), String::new())]);
            assert!(st.sources_checked, "the Updates group is shown");
        }
        assert_eq!(commands(&runner), [words(&["snap", "refresh", "--list"])], "asked without root");
        runner.prepare(crate::platform::When::Arg("firefox".into()), 0, "");
        hub.update(vec!["snap\\firefox".into()]);
        until_idle(&hub);
        assert_eq!(commands(&runner)[1], words(&["/usr/bin/pkexec", "/usr/bin/snap", "refresh", "--", "firefox"]));
    }

    #[test]
    fn up_to_date_snaps_are_a_check_too() {
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(crate::platform::When::Arg("--list".into()), 0, "All snaps up to date.\n");
        let hub = hub_of(ctx, vec![snap_row("firefox", "Firefox")]);
        hub.refresh();
        crate::addons::until("the list is read", || !hub.lock().listing);
        assert!(hub.lock().sources_checked);
        assert!(hub.lock().apps.iter().all(|a| a.available.is_empty()));
    }

    /// Reads this PC's snaps through `snap list`, when snapd is here.
    #[test]
    #[ignore]
    fn real_linux_lists_its_snaps() {
        let root = FsRoot::system();
        if !root.probe(SNAPD) {
            println!("snapd is not on this PC: skipped");
            return;
        }
        let apps = read_apps(&root, &crate::platform::SystemRunner).apps.into_iter().filter(|a| a.source == Source::Snap).collect::<Vec<_>>();
        println!("{} snaps, {} desktop apps", apps.len(), apps.iter().filter(|a| a.desktop_app).count());
        for a in &apps {
            println!("{:<32} {:<20} {:>12} {:<20} {} {}", a.name, a.version, a.size_reported, a.publisher, a.package, a.desktop_app);
        }
        assert!(apps.iter().all(|a| a.source == Source::Snap && !a.version.is_empty() && !a.package.is_empty()));
    }
}
