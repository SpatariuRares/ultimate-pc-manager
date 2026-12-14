//! macOS: the apps in `/Applications` and `~/Applications` (their
//! Info.plist), marked as Mac App Store apps when they carry a receipt and
//! as Homebrew casks when a cask installed them; when each was last opened
//! from Spotlight's metadata (`mdls`, through the process runner).
//! There is no uninstall registry, Store package or UserAssist here.

use super::*;
use crate::fs_root::FsRoot;

/// The application folders' bundles and Homebrew's casks stand for the
/// uninstall registry on a Mac.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::UninstallRegistry];
/// Spotlight records when an app was last opened.
pub const USE_RECORDED: bool = true;
/// The application folders hold apps, not packages.
pub const PACKAGE_VIEW: bool = false;

/// This Mac's apps (their signers are checked after the list is shown).
/// In the app's tests it is empty: a page test would otherwise measure
/// every app on the Mac running them. The reader is tested on fixture
/// roots ([`read_apps`]) and on this Mac by an ignored `real_mac_` test.
pub fn list_registry() -> Vec<App> {
    if cfg!(test) {
        return Vec::new();
    }
    system_apps()
}

/// The apps of this Mac's own application folders and Caskroom.
fn system_apps() -> Vec<App> {
    let home = std::env::var("HOME").unwrap_or_default();
    read_apps(&FsRoot::system(), &home)
}
pub fn list_msix_and_links(_: &AddonContext) -> (Vec<App>, Vec<Link>) {
    (Vec::new(), Vec::new())
}
pub fn user_assist() -> Vec<Opened> {
    Vec::new()
}

/// No source of the list checks for newer versions here.
pub fn updates(_: &AddonContext, _: &mut [App]) -> Checked {
    Checked::default()
}

/// Gives each app bundle the time Spotlight last saw it opened, asked of
/// `mdls` in one run through the context's process runner. An app Spotlight
/// has no date for keeps what was known.
pub fn last_opened(ctx: &AddonContext, apps: &mut [App]) {
    let paths: Vec<String> = apps.iter().filter(|a| a.location.ends_with(".app")).map(|a| a.location.clone()).collect();
    if paths.is_empty() {
        return;
    }
    let mut args = vec!["-name", "kMDItemLastUsedDate", "-name", "kMDItemPath"];
    args.extend(paths.iter().map(String::as_str));
    // mdls ends with 1 when one of the paths is gone; the others are still printed.
    let stop = std::sync::atomic::AtomicBool::new(false);
    let Some(crate::addons::package_manager::readiness::Answer::Exited(_, text)) = crate::addons::package_manager::readiness::ask(ctx, "mdls", &args, &stop, crate::addons::package_manager::readiness::Locale::User) else {
        return;
    };
    let seen: HashMap<String, i64> = parse_last_used(&text).into_iter().collect();
    for a in apps.iter_mut() {
        if let Some(when) = seen.get(&a.location) {
            a.last_used = Some(*when);
        }
    }
}

/// The (bundle path, unix seconds) pairs of `mdls -name kMDItemLastUsedDate
/// -name kMDItemPath`: each file's date line, then its path line. The path
/// is the data volume's ("/System/Volumes/Data/Applications/…"); it is
/// given as the firmlinked path the app folders list.
fn parse_last_used(text: &str) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let mut when = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "kMDItemLastUsedDate" => when = parse_date(value),
            "kMDItemPath" => {
                let path = value.trim_matches('"');
                let path = path.strip_prefix("/System/Volumes/Data").filter(|p| p.starts_with('/')).unwrap_or(path);
                if let Some(w) = when.take() {
                    out.push((path.to_string(), w));
                }
            }
            _ => {}
        }
    }
    out
}

/// "2026-11-30 09:08:53 +0000" → unix seconds.
fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let (date, time, zone) = (parts.next()?, parts.next()?, parts.next()?);
    let d: Vec<i64> = date.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let t: Vec<i64> = time.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    if d.len() != 3 || t.len() != 3 || zone.len() != 5 {
        return None;
    }
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let offset = sign * (zone[1..3].parse::<i64>().ok()? * 3600 + zone[3..5].parse::<i64>().ok()? * 60);
    Some(days_from_civil(d[0], d[1], d[2]) * 86_400 + t[0] * 3600 + t[1] * 60 + t[2] - offset)
}

/// Days since 1970-01-01 of a calendar date (the inverse of [`civil`]).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The application folders under the root, besides the user's own
/// (`~/Applications`).
const APP_FOLDERS: [&str; 1] = ["Applications"];

/// Where Homebrew keeps its casks on Apple Silicon and on Intel Macs.
const CASKROOMS: [&str; 2] = ["opt/homebrew/Caskroom", "usr/local/Caskroom"];

/// The apps under `root`: the bundles of the application folders (and of
/// `home`'s), then the casks. Each source is read on its own, so one that
/// can't be read never hides what the others found.
pub fn read_apps(root: &FsRoot, home: &str) -> Vec<App> {
    let mut apps = Vec::new();
    for folder in APP_FOLDERS {
        apps.extend(bundles(&root.path(folder), false).unwrap_or_default());
    }
    if !home.is_empty() {
        apps.extend(bundles(&root.path(home).join("Applications"), true).unwrap_or_default());
    }
    for caskroom in CASKROOMS {
        for cask in casks(&root.path(caskroom)).unwrap_or_default() {
            add_cask(&mut apps, cask);
        }
    }
    apps
}

/// The `.app` bundles of `folder` and of its plain subfolders
/// (`/Applications/Utilities`). A missing folder has none; one that can't
/// be read is an error.
fn bundles(folder: &std::path::Path, user_scope: bool) -> Result<Vec<App>, String> {
    let entries = match std::fs::read_dir(folder) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", folder.display())),
    };
    let mut apps = Vec::new();
    for e in entries.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !path.is_dir() {
            continue;
        }
        if name.ends_with(".app") {
            apps.push(bundle(&path, user_scope));
        } else if let Ok(inner) = std::fs::read_dir(&path) {
            for i in inner.flatten() {
                if i.file_name().to_string_lossy().ends_with(".app") && i.path().is_dir() {
                    apps.push(bundle(&i.path(), user_scope));
                }
            }
        }
    }
    Ok(apps)
}

/// One bundle: its name as the Finder shows it, its version from its
/// Info.plist, the Mac App Store when it carries a receipt.
fn bundle(path: &std::path::Path, user_scope: bool) -> App {
    let location = path.display().to_string();
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let info = std::fs::read(path.join("Contents/Info.plist")).ok().and_then(|b| crate::plist::parse(&b));
    let text = |key: &str| info.as_ref().and_then(|i| i.get(key)).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(String::from);
    let version = text("CFBundleShortVersionString").or_else(|| text("CFBundleVersion")).unwrap_or_default();
    let store = path.join("Contents/_MASReceipt/receipt").is_file();
    App {
        key: format!("bundle:{location}"),
        name,
        version,
        source: if store { Source::AppStore } else { Source::Bundle },
        user_scope,
        location,
        ..Default::default()
    }
}

/// A cask as its Caskroom keeps it.
#[derive(Debug)]
struct Cask {
    token: String,
    version: String,
    /// Its version's folder in the Caskroom.
    folder: String,
    /// The app bundles it put in an application folder ("Blender.app").
    apps: Vec<String>,
}

/// The casks of a Caskroom: one folder per token, the installed version's
/// folder in it, and the apps its install receipt names. No Caskroom (no
/// Homebrew) has none; one that can't be read is an error.
fn casks(caskroom: &std::path::Path) -> Result<Vec<Cask>, String> {
    let entries = match std::fs::read_dir(caskroom) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", caskroom.display())),
    };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let token = e.file_name().to_string_lossy().into_owned();
        let dir = e.path();
        if token.starts_with('.') || !dir.is_dir() {
            continue;
        }
        let mut versions: Vec<String> = std::fs::read_dir(&dir)
            .map(|v| v.flatten().map(|v| v.file_name().to_string_lossy().into_owned()).filter(|v| !v.starts_with('.')).collect())
            .unwrap_or_default();
        // By number, so 4.10.0 is newer than 4.9.0.
        versions.sort_by(|a, b| crate::addons::installed_apps::page::compare_versions(a, b));
        let version = versions.pop().unwrap_or_default();
        let receipt = std::fs::read_to_string(dir.join(".metadata/INSTALL_RECEIPT.json")).unwrap_or_default();
        out.push(Cask { folder: dir.join(&version).display().to_string(), token, version, apps: receipt_apps(&receipt) });
    }
    Ok(out)
}

/// The app bundles an install receipt's uninstall artifacts name.
fn receipt_apps(json: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let artifacts = v["uninstall_artifacts"].as_array().cloned().unwrap_or_default();
    artifacts.iter().flat_map(|a| a["app"].as_array().cloned().unwrap_or_default()).filter_map(|a| a.as_str().map(String::from)).collect()
}

/// Marks the bundles a cask installed as the cask's; a cask without a
/// bundle in an application folder is listed on its own.
fn add_cask(apps: &mut Vec<App>, cask: Cask) {
    let mut found = false;
    for a in apps.iter_mut().filter(|a| a.source != Source::Cask) {
        let file = std::path::Path::new(&a.location).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        if cask.apps.contains(&file) {
            a.source = Source::Cask;
            a.package = cask.token.clone();
            found = true;
        }
    }
    if found {
        return;
    }
    let name = cask.apps.first().map(|a| a.trim_end_matches(".app").to_string()).unwrap_or_else(|| cask.token.clone());
    apps.push(App {
        key: format!("cask:{}", cask.token),
        name,
        version: cask.version,
        source: Source::Cask,
        package: cask.token,
        location: cask.folder,
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> FsRoot {
        FsRoot::at(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/apps").join(name))
    }

    /// (name, version, source, user scope, cask token) of each app, by name.
    fn rows(apps: &[App]) -> Vec<(String, String, Source, bool, String)> {
        let mut v: Vec<_> = apps.iter().map(|a| (a.name.clone(), a.version.clone(), a.source, a.user_scope, a.package.clone())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    fn row(name: &str, version: &str, source: Source, user: bool, token: &str) -> (String, String, Source, bool, String) {
        (name.into(), version.into(), source, user, token.into())
    }

    #[test]
    fn bundles_store_apps_and_casks_are_listed_each_with_its_source() {
        let apps = read_apps(&fixture("full"), "/Users/me");
        assert_eq!(
            rows(&apps),
            [
                row("Blender", "4.2.0", Source::Cask, false, "blender"),
                row("Grapher Plus", "1.4", Source::Bundle, false, ""),
                row("Local Tool", "7", Source::Bundle, true, ""),
                row("No Plist", "", Source::Bundle, false, ""),
                row("Notes Pro", "5.0.3", Source::AppStore, false, ""),
                row("Sketchpad", "2.1", Source::Bundle, false, ""),
                row("quicklook-json", "0.9", Source::Cask, false, "quicklook-json"),
            ]
        );
        let blender = apps.iter().find(|a| a.name == "Blender").unwrap();
        assert!(blender.location.ends_with("full/Applications/Blender.app"), "{}", blender.location);
        let plugin = apps.iter().find(|a| a.name == "quicklook-json").unwrap();
        assert!(plugin.location.ends_with("full/opt/homebrew/Caskroom/quicklook-json/0.9"), "{}", plugin.location);
    }

    #[test]
    fn the_installed_version_of_a_cask_is_its_highest_by_number() {
        let room = std::env::temp_dir().join(format!("upcm-cask-versions-{}", std::process::id()));
        for v in ["4.9.0", "4.10.0", "4.2.1"] {
            std::fs::create_dir_all(room.join("blender").join(v)).unwrap();
        }
        let casks = casks(&room).unwrap();
        let _ = std::fs::remove_dir_all(&room);
        assert_eq!(casks.iter().map(|c| c.version.as_str()).collect::<Vec<_>>(), ["4.10.0"]);
    }

    #[test]
    fn last_opened_comes_from_spotlight_through_the_process_runner() {
        use crate::platform::{Launch, When};
        let (ctx, runner) = AddonContext::recording();
        let spotlight = "kMDItemLastUsedDate = 2026-11-30 09:08:53 +0000\n\
                         kMDItemPath         = \"/System/Volumes/Data/Applications/Blender.app\"\n\
                         kMDItemLastUsedDate = (null)\n\
                         kMDItemPath         = \"/Applications/Sketchpad.app\"\n";
        runner.prepare(When::Arg("kMDItemLastUsedDate".into()), 0, spotlight);
        let mut apps = vec![
            App { name: "Blender".into(), location: "/Applications/Blender.app".into(), source: Source::Cask, ..Default::default() },
            App { name: "Sketchpad".into(), location: "/Applications/Sketchpad.app".into(), last_used: Some(5), ..Default::default() },
            App { name: "plugin".into(), location: "/opt/homebrew/Caskroom/plugin/1.0".into(), source: Source::Cask, ..Default::default() },
        ];
        last_opened(&ctx, &mut apps);
        // 2026-11-30 09:08:53 UTC.
        assert_eq!(apps[0].last_used, Some(1_796_029_733));
        assert_eq!(apps[1].last_used, Some(5), "never opened: what was known stays");
        assert_eq!(apps[2].last_used, None);
        let launches = runner.launches();
        assert_eq!(launches.len(), 1, "{launches:?}");
        let Launch::Run { program, args, .. } = &launches[0] else { panic!("{launches:?}") };
        assert_eq!(program, "mdls");
        assert_eq!(args, &["-name", "kMDItemLastUsedDate", "-name", "kMDItemPath", "/Applications/Blender.app", "/Applications/Sketchpad.app"]);
    }

    fn uninstalled(app: App, reply: &str) -> (Vec<crate::platform::Launch>, Option<(String, bool)>) {
        use crate::platform::When;
        let (ctx, runner) = AddonContext::recording();
        runner.prepare(When::Arg(reply.into()), 0, "");
        let hub = Hub::new(ctx).with_registry(Vec::new);
        let key = app.key.clone();
        hub.lock().apps = vec![app];
        hub.uninstall(vec![key]);
        for _ in 0..1000 {
            if hub.lock().busy.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let message = hub.lock().message.clone();
        (runner.launches(), message)
    }

    #[test]
    fn uninstalling_a_bundle_moves_it_to_the_trash() {
        let gone = std::env::temp_dir().join(format!("upcm-161-{}/Gone.app", std::process::id())).display().to_string();
        let app = App { key: format!("bundle:{gone}"), name: "Gone".into(), location: gone.clone(), source: Source::AppStore, ..Default::default() };
        let (launches, message) = uninstalled(app, &gone);
        let crate::platform::Launch::Run { program, args, .. } = &launches[0] else { panic!("{launches:?}") };
        assert_eq!(program, "osascript");
        assert_eq!(args.last(), Some(&gone));
        assert_eq!(message, Some(("Gone was uninstalled.".into(), false)));
    }

    #[test]
    fn a_bundle_still_there_after_the_trash_is_reported() {
        let here = env!("CARGO_MANIFEST_DIR").to_string();
        let app = App { key: format!("bundle:{here}"), name: "Kept".into(), location: here.clone(), source: Source::Bundle, ..Default::default() };
        let (_, message) = uninstalled(app, &here);
        assert_eq!(message, Some((format!("Kept is still in {here}."), true)));
    }

    #[test]
    fn uninstalling_a_cask_runs_homebrew() {
        let app = App { key: "bundle:/Applications/Blender.app".into(), name: "Blender".into(), location: "/Applications/Blender.app".into(), source: Source::Cask, package: "blender".into(), ..Default::default() };
        let (launches, message) = uninstalled(app, "blender");
        let crate::platform::Launch::Run { program, args, .. } = &launches[0] else { panic!("{launches:?}") };
        assert!(program.ends_with("brew"), "{program}");
        assert_eq!(args, &["uninstall", "--cask", "blender"]);
        assert_eq!(message, Some(("Blender was uninstalled.".into(), false)));
    }

    #[test]
    fn a_running_cask_uninstall_offers_stop_and_stopping_ends_homebrew() {
        let (ctx, runner) = AddonContext::recording();
        runner.hold();
        let hub = Hub::new(ctx).with_registry(Vec::new);
        let app = App { key: "cask:blender".into(), name: "Blender".into(), source: Source::Cask, package: "blender".into(), ..Default::default() };
        hub.lock().apps = vec![app];
        hub.uninstall(vec!["cask:blender".into()]);
        runner.wait_for(1);
        assert!(hub.lock().waiting, "the page offers Stop while Homebrew runs");
        hub.stop_waiting();
        for _ in 0..1000 {
            if hub.lock().busy.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        runner.release();
        assert_eq!(runner.stopped(), 1, "Homebrew was ended");
        let message = hub.lock().message.clone();
        assert_eq!(message, Some(("Stopped uninstalling Blender.".into(), true)));
    }

    /// Reads this Mac's application folders (read-only) and asks Spotlight.
    #[test]
    #[ignore]
    fn real_mac_lists_its_apps() {
        let t = std::time::Instant::now();
        let mut apps = system_apps();
        println!("{} apps in {:?}", apps.len(), t.elapsed());
        last_opened(&AddonContext::system(crate::availability::Availability::this_system()), &mut apps);
        println!("last opened in {:?}", t.elapsed());
        for a in &apps {
            println!("{:<40} {:<14} {:<14} {:<24} {:?}", a.name, a.version, a.source.english_label(), a.publisher, a.last_used.map(ymd));
        }
        assert!(!apps.is_empty());
    }

    /// The publisher of the hub's only app, once it has one (or after 10 s).
    fn signed_publisher(hub: &Hub) -> String {
        hub.refresh();
        for _ in 0..1000 {
            if hub.lock().apps.first().is_some_and(|a| !a.publisher.is_empty()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let publisher = hub.lock().apps[0].publisher.clone();
        publisher
    }

    fn calculator() -> App {
        let path = "/System/Applications/Calculator.app";
        App { key: format!("bundle:{path}"), name: "Calculator".into(), location: path.into(), source: Source::Bundle, ..Default::default() }
    }

    /// The signer is checked after the list is shown (a check reads the
    /// executable).
    #[test]
    fn a_listed_bundle_gets_its_signer_after_the_list() {
        let (ctx, _) = AddonContext::recording();
        let hub = Hub::new(ctx).with_registry(|| vec![calculator()]).with_measure(|_, _| 0).with_signer(|path| (path == "/System/Applications/Calculator.app").then(|| "Apple".to_string()));
        assert_eq!(signed_publisher(&hub), "Apple");
    }

    /// The real check, on a system app, read-only. Ignored: it loads the
    /// Security framework, which skews the process-wide CPU times other
    /// tests measure.
    #[test]
    #[ignore]
    fn real_mac_a_listed_bundle_gets_its_signer_after_the_list() {
        let (ctx, _) = AddonContext::recording();
        let hub = Hub::new(ctx).with_registry(|| vec![calculator()]);
        assert_eq!(signed_publisher(&hub), "Apple");
    }

    #[test]
    fn no_bundle_asks_spotlight_nothing() {
        let (ctx, runner) = AddonContext::recording();
        last_opened(&ctx, &mut [App { location: "/opt/homebrew/Caskroom/x/1".into(), ..Default::default() }]);
        assert!(runner.launches().is_empty());
    }

    #[test]
    fn a_caskroom_that_cannot_be_read_does_not_hide_the_bundles() {
        let apps = read_apps(&fixture("broken-casks"), "/Users/me");
        assert_eq!(rows(&apps), [row("Sketchpad", "2.1", Source::Bundle, false, "")]);
    }

    #[test]
    fn an_application_folder_that_cannot_be_read_does_not_hide_the_casks() {
        let apps = read_apps(&fixture("broken-bundles"), "/Users/me");
        assert_eq!(rows(&apps), [row("Blender", "4.2.0", Source::Cask, false, "blender")]);
    }
}
