//! Tests for `crate::addons::package_manager::installed`.

use std::sync::{Arc, Mutex};

use super::super::Commands;
use super::*;
use crate::addons::{until, AddonHost, Entry};
use crate::platform::{Launch, PageContext, RecordingRunner, When};
use crate::sampler::Snapshot;
use crate::settings::Settings;
use crate::test_ui::page_text;
use serde_json::json;

/// The sources the page tests run on.
const WINDOWS: catalog::Sources = catalog::Sources::on(crate::system::System::Windows);

use crate::platform::winget::{describe, NO_PACKAGE_FOUND, UNINSTALL_COMMAND_FAILED};

#[test]
fn on_linux_one_failing_source_does_not_hide_the_others_installed_packages() {
    let linux = catalog::Sources::on(crate::system::System::Linux);
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("--app".into()), 1, "error: boom\n");
    runner.prepare(When::Arg("GetPackages".into()), 0, "Package\t1\thtop;3.3.0-4.fc41;x86_64;installed:updates\tInteractive process viewer\n");
    let Some(Listing::Read { packages, note }) = read_list(linux, &ctx, true, &AtomicBool::new(false)) else { panic!("expected a listing") };
    assert_eq!(packages.iter().map(|p| (p.name.as_str(), p.catalog.as_str())).collect::<Vec<_>>(), [("htop", "packagekit")]);
    assert_eq!(note.as_deref(), Some("Flatpak: Flatpak could not list the installed apps (exit code 1). error: boom"));
    // Without PackageKit, Flatpak's apps alone, and no note.
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("--app".into()), 0, "VLC\torg.videolan.VLC\t3.0.21\tsystem\n");
    let Some(Listing::Read { packages, note }) = read_list(linux, &ctx, true, &AtomicBool::new(false)) else { panic!("expected a listing") };
    assert_eq!(packages.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["org.videolan.VLC"]);
    assert_eq!(note, None);
    // Every source failing: the listing failed.
    let (ctx, runner) = AddonContext::recording();
    runner.prepare(When::Arg("--app".into()), 1, "error: boom\n");
    runner.prepare(When::Arg("GetPackages".into()), 1, "org.freedesktop.DBus.Error.NoReply: PackageKit did not answer");
    assert_eq!(
        read_list(linux, &ctx, true, &AtomicBool::new(false)),
        Some(Listing::Failed(
            "Flatpak: Flatpak could not list the installed apps (exit code 1). error: boom\nPackageKit: PackageKit could not list the installed packages: org.freedesktop.DBus.Error.NoReply: PackageKit did not answer".into()
        ))
    );
}

/// A `winget list` table with these rows (name, id, version, available,
/// source), padded the way winget pads it.
fn table(rows: &[(&str, &str, &str, &str, &str)]) -> String {
    let line = |c: (&str, &str, &str, &str, &str)| format!("{:<22}{:<52}{:<10}{:<11}{}", c.0, c.1, c.2, c.3, c.4).trim_end().to_string();
    let mut out = vec![line(("Name", "Id", "Version", "Available", "Source")), "-".repeat(100)];
    out.extend(rows.iter().map(|r| line(*r)));
    out.join("\n") + "\n"
}

fn list() -> String {
    table(&[
        ("VLC media player", "VideoLAN.VLC", "3.0.20", "3.0.21", "winget"),
        ("Git", "Git.Git", "2.47.0", "", "winget"),
        ("Old Tool", "ARP\\Machine\\X64\\OldTool", "1.0", "", ""),
        ("Calculator", "MSIX\\Microsoft.WindowsCalculator_11.2_x64__8wekyb", "11.2", "", ""),
        ("Notes", "9WZDNCRFHVQM", "4.1", "4.2", "msstore"),
    ])
}

fn package(name: &str, id: &str, version: &str, available: &str, catalog: &str) -> Package {
    Package { name: name.into(), id: id.into(), version: version.into(), available: available.into(), catalog: catalog.into() }
}

fn vlc() -> Package {
    package("VLC media player", "VideoLAN.VLC", "3.0.20", "3.0.21", "winget")
}

fn frame(mut f: impl FnMut(&mut egui::Ui, &mut PageContext)) {
    let (settings, sample) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    // The app\'s faces, as at start-up: pages draw in them.
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| f(ui, &mut PageContext::new(&settings, &sample)));
    });
}

struct Page {
    host: AddonHost,
    runner: Arc<RecordingRunner>,
    view: Arc<Mutex<State>>,
    commands: Commands,
    logs: std::path::PathBuf,
}

impl Page {
    /// A host holding only Package Manager (on, its logs in a scratch
    /// folder); registry entries come from `entry_of`.
    fn new(tag: &str, entry_of: fn(&str) -> Option<uninstaller::Target>) -> Page {
        Page::with(tag, entry_of, false)
    }

    /// Like [`Page::new`], the app running as administrator when `admin`.
    fn with(tag: &str, entry_of: fn(&str) -> Option<uninstaller::Target>, admin: bool) -> Page {
        let logs = std::env::temp_dir().join(format!("upcm-pm118-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&logs);
        let mut pm = PackageManager::on(crate::system::System::Windows);
        pm.logs = logs.clone();
        pm.fallback.entry_of = entry_of;
        pm.fallback.admin = if admin { |_| true } else { |_| false };
        let (view, commands) = (pm.view(), pm.commands());
        let (host, runner) = AddonHost::for_tests_with(vec![Entry::Addon(Box::new(pm))], &json!({ ID: { "enabled": true } }));
        Page { host, runner, view, commands, logs }
    }

    /// The user does `command` on the page (applied at its next frame).
    fn act(&mut self, command: Command) {
        lock_state(&self.commands).push(command);
        let host = &mut self.host;
        frame(|ui, page| {
            host.ui(ID, ui, page);
        });
    }

    fn state(&self) -> State {
        lock_state(&self.view).clone()
    }

    /// The arguments of each winget run whose first argument is `verb`.
    fn winget(&self, verb: &str) -> Vec<Vec<String>> {
        self.runner
            .launches()
            .iter()
            .filter_map(|l| match l {
                Launch::Run { program, args, .. } if program == "winget" && args.first().map(String::as_str) == Some(verb) => Some(args.clone()),
                _ => None,
            })
            .collect()
    }

    /// How many times the whole list was read (not one package's check).
    fn full_lists(&self) -> usize {
        self.winget("list").iter().filter(|a| a.get(1).map(String::as_str) != Some("--id")).count()
    }

    /// Lists the installed packages from `text`.
    fn listed(&mut self, text: &str) {
        self.runner.prepare(When::Arg("list".into()), 0, text);
        self.act(Command::ListInstalled);
        until("the list is read", || matches!(self.state().installed.listing, Listing::Read { .. }));
    }

    fn series_done(&self) -> bool {
        self.state().batch.is_some_and(|b| b.done)
    }

    fn removed(&self) -> Option<Result<String, String>> {
        self.state().installed.removal.and_then(|r| r.outcome)
    }

    /// What the shared uninstaller started (a program waited for, or
    /// the PowerShell script that removes a Store package; readiness's
    /// own PowerShell checks are not its).
    fn fallback(&self) -> Vec<Launch> {
        let removal = |l: &Launch| matches!(l, Launch::Run { program, args, .. } if program == "powershell.exe" && args.iter().any(|a| a == "-Package"));
        self.runner.launches().into_iter().filter(|l| matches!(l, Launch::StartAndWait { .. }) || removal(l)).collect()
    }

    /// The add-ons the queue's finished jobs came from.
    fn finished_jobs(&self) -> Vec<&'static str> {
        self.host.context().install_queue().take_finished()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.logs);
    }
}

fn no_entry(_: &str) -> Option<uninstaller::Target> {
    None
}

#[test]
fn the_list_shows_every_installed_package_and_which_have_a_newer_version() {
    let mut page = Page::new("list", no_entry);
    page.listed(&list());
    assert_eq!(page.winget("list"), [["list", "--disable-interactivity", "--accept-source-agreements"]]);
    let st = page.state();
    let Listing::Read { packages, note } = &st.installed.listing else { unreachable!() };
    assert_eq!(packages.len(), 5);
    assert_eq!(packages[2], package("Old Tool", "ARP\\Machine\\X64\\OldTool", "1.0", "", ""), "no catalog handles it");
    assert_eq!(*note, None);
    assert_eq!(st.installed.updates(), [vlc(), package("Notes", "9WZDNCRFHVQM", "4.1", "4.2", "msstore")]);
}

#[test]
fn a_shortened_id_is_left_out_and_said() {
    let (packages, shortened) = catalog::parse_list(&table(&[("Long", "Vendor.SomeVeryLongPackageNameThatGotCu\u{2026}", "1.0", "1.1", "winget"), ("Git", "Git.Git", "2.47.0", "", "winget")]));
    assert_eq!((packages.len(), shortened), (1, 1));
}

#[test]
fn a_failed_list_says_why() {
    let mut page = Page::new("listfail", no_entry);
    page.runner.prepare(When::Arg("list".into()), 1603, "");
    page.act(Command::ListInstalled);
    until("the list is read", || page.state().installed.listing != Listing::Reading);
    assert_eq!(page.state().installed.listing, Listing::Failed("winget could not list the installed packages: exit code 1603.".into()));
}

#[test]
fn updating_one_package_runs_winget_upgrade_through_the_queue_and_sums_it_up_in_update_words() {
    let mut page = Page::new("update1", no_entry);
    page.runner.prepare(When::Arg("upgrade".into()), 0, "Successfully installed");
    page.act(Command::Update(vlc().update()));
    until("the series ends", || page.series_done());
    let upgrades = page.winget("upgrade");
    assert_eq!(upgrades.len(), 1);
    assert_eq!(upgrades[0][..8], ["upgrade", "--id", "VideoLAN.VLC", "--exact", "--source", "winget", "--silent", "--disable-interactivity"]);
    assert!(!upgrades[0].contains(&"--no-upgrade".to_string()));
    let b = page.state().batch.unwrap();
    assert!(b.items[0].log.as_ref().is_some_and(|l| l.starts_with(&page.logs)), "it has its log");
    assert_eq!(b.summary(WINDOWS), ["VLC media player was updated."]);
    assert_eq!(b.items[0].status.text(b.kind), "Updated");
    assert_eq!(page.finished_jobs(), [ID], "the queue noted the job: the packages changed");
}

#[test]
fn updating_in_series_goes_on_after_a_failure_and_retries_only_the_failed_one_as_an_update() {
    let mut page = Page::new("updateall", no_entry);
    page.runner.prepare(When::Arg("Vendor.A".into()), 0, "");
    page.runner.prepare(When::Arg("Vendor.B".into()), 1603, "");
    page.runner.prepare(When::Arg("Vendor.C".into()), 3010, "");
    let pkg = |n: &str| package(n, &format!("Vendor.{n}"), "1.0", "2.0", "winget").update();
    page.act(Command::UpdateAll(vec![pkg("A"), pkg("B"), pkg("C")]));
    until("the series ends", || page.series_done());
    assert_eq!(page.winget("upgrade").iter().map(|a| a[2].as_str()).collect::<Vec<_>>(), ["Vendor.A", "Vendor.B", "Vendor.C"]);
    assert_eq!(page.state().batch.unwrap().summary(WINDOWS), ["Updated: A.", "Updated, restart Windows to finish: C.", "Failed: B (exit code 1603)."]);
    assert_eq!(page.finished_jobs(), [ID], "one queue job for the whole series");

    page.runner.prepare(When::Arg("Vendor.B".into()), 0, "");
    page.act(Command::RetryFailed);
    until("the retry ends", || page.series_done() && page.state().batch.unwrap().items.len() == 1);
    assert_eq!(page.winget("upgrade").len(), 4, "retried with upgrade");
    assert!(page.winget("install").is_empty(), "never installed");
    assert_eq!(page.state().batch.unwrap().summary(WINDOWS), ["B was updated."]);
}

#[test]
fn an_update_is_checked_with_winget_list_and_one_not_found_at_its_new_version_is_told_apart() {
    let mut page = Page::new("updatecheck", no_entry);
    let row = |version: &str| table(&[("VLC media player", "VideoLAN.VLC", version, "", "winget")]);
    page.runner.prepare(When::Arg("upgrade".into()), 0, "Successfully installed");
    page.runner.prepare(When::Arg("list".into()), 0, &row("3.0.20"));
    page.act(Command::Update(vlc().update()));
    until("the series ends", || page.series_done());
    assert_eq!(page.winget("list"), [["list", "--id", "VideoLAN.VLC", "--exact", "--disable-interactivity", "--accept-source-agreements"]]);
    let b = page.state().batch.unwrap();
    assert_eq!(
        b.summary(WINDOWS),
        ["VLC media player failed: updated according to winget (exit code 0), but version 3.0.21 is not found among the installed packages."]
    );

    page.runner.prepare(When::Arg("upgrade".into()), 0, "Successfully installed");
    page.runner.prepare(When::Arg("list".into()), 0, &row("3.0.21"));
    page.act(Command::Update(vlc().update()));
    until("the second series ends", || page.series_done() && page.winget("list").len() == 2);
    assert_eq!(page.state().batch.unwrap().summary(WINDOWS), ["VLC media player was updated."]);
}

#[test]
fn a_catalog_package_is_uninstalled_by_its_catalog_then_checked_gone() {
    let mut page = Page::new("catalog", no_entry);
    page.runner.prepare(When::Arg("uninstall".into()), 0, "");
    page.runner.prepare(When::Arg("--exact".into()), NO_PACKAGE_FOUND, "");
    page.act(Command::Uninstall(vlc()));
    until("the uninstall ends", || page.removed().is_some());
    let runs = page.winget("uninstall");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0][..8], ["uninstall", "--id", "VideoLAN.VLC", "--exact", "--source", "winget", "--silent", "--disable-interactivity"]);
    assert_eq!(page.winget("list"), [["list", "--id", "VideoLAN.VLC", "--exact", "--disable-interactivity", "--accept-source-agreements"]], "checked gone");
    assert_eq!(page.removed(), Some(Ok("VLC media player was uninstalled.".into())));
    assert!(page.fallback().is_empty(), "the shared uninstaller is not used");
    assert_eq!(page.finished_jobs(), [ID]);
}

#[test]
fn a_failed_uninstall_says_so_in_words_and_a_refused_one_names_administrator_rights() {
    let mut page = Page::new("failed-text", no_entry);
    page.runner.prepare(When::Arg("uninstall".into()), 1603, "");
    page.act(Command::Uninstall(vlc()));
    until("the uninstall ends", || page.removed().is_some());
    assert_eq!(page.removed(), Some(Err("VLC media player could not be uninstalled: exit code 1603.".into())));

    let mut page = Page::new("restart-text", no_entry);
    page.runner.prepare(When::Arg("uninstall".into()), 3010, "");
    page.runner.prepare(When::Arg("--exact".into()), NO_PACKAGE_FOUND, "");
    page.act(Command::Uninstall(vlc()));
    until("the uninstall ends", || page.removed().is_some());
    assert_eq!(page.removed(), Some(Ok("VLC media player was uninstalled; restart Windows to finish (3010).".into())));

    let mut page = Page::new("cancel-text", no_entry);
    page.runner.prepare(When::Arg("uninstall".into()), 1602, "");
    page.act(Command::Uninstall(vlc()));
    until("the uninstall ends", || page.removed().is_some());
    assert_eq!(page.removed(), Some(Err("VLC media player was not uninstalled: the installation was cancelled (1602).".into())));

    let mut page = Page::new("admin-text", no_entry);
    page.runner.prepare(When::Arg("uninstall".into()), UNINSTALL_COMMAND_FAILED, "");
    page.act(Command::Uninstall(vlc()));
    until("the uninstall ends", || page.removed().is_some());
    let removed = page.removed();
    let Some(Err(text)) = removed else { panic!("{removed:?}") };
    assert!(text.starts_with("VLC media player could not be uninstalled: "), "{text}");
    assert!(text.ends_with("Uninstalling it needs administrator rights: restart the app as administrator and try again."), "{text}");
}

#[test]
fn a_catalog_package_still_listed_after_its_uninstall_is_told() {
    let mut page = Page::new("still", no_entry);
    page.runner.prepare(When::Arg("uninstall".into()), 0, "");
    page.runner.prepare(When::Arg("--exact".into()), 0, &table(&[("VLC media player", "VideoLAN.VLC", "3.0.20", "", "winget")]));
    page.act(Command::Uninstall(vlc()));
    until("the uninstall ends", || page.removed().is_some());
    assert_eq!(page.removed(), Some(Err("VLC media player is still installed after winget uninstalled it (exit code 0).".into())));
}

fn old_tool_entry(key: &str) -> Option<uninstaller::Target> {
    (key == "HKLM\\OldTool").then(|| uninstaller::Target::Registry { key: key.into(), command: "uninst.exe /S".into(), msi_code: String::new() })
}

#[test]
fn an_entry_no_catalog_handles_falls_back_on_the_shared_uninstaller() {
    let mut page = Page::new("arp", old_tool_entry);
    page.act(Command::Uninstall(package("Old Tool", "ARP\\Machine\\X64\\OldTool", "1.0", "", "")));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.winget("uninstall").is_empty(), "winget is not asked");
    assert_eq!(page.fallback(), [Launch::StartAndWait { program: "uninst.exe".into(), args: vec!["/S".into()] }], "the registered uninstaller runs, waited for");
    assert_eq!(page.removed(), Some(Err("Not launched: test executor.".into())), "the shared uninstaller's outcome");
    assert_eq!(page.finished_jobs(), [ID]);
}

#[cfg(not(windows))]
#[test]
fn a_store_entry_is_not_removed_where_there_are_no_store_packages() {
    let mut page = Page::new("msix-none", no_entry);
    page.act(Command::Uninstall(package("Calculator", "MSIX\\Calc_1.0_x64__abc", "1.0", "", "")));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty(), "{:?}", page.fallback());
    assert_eq!(page.removed(), Some(Err(crate::availability::not_read_on_this_system())));
}

// Windows only: Store packages are removed with PowerShell.
#[cfg(windows)]
#[test]
fn a_store_entry_no_catalog_handles_is_removed_for_this_account() {
    let mut page = Page::new("msix", no_entry);
    page.act(Command::Uninstall(package("Calculator", "MSIX\\Calc_1.0_x64__abc", "1.0", "", "")));
    until("the uninstall ends", || page.removed().is_some());
    assert!(matches!(page.fallback().as_slice(), [Launch::Run { args, .. }] if args.ends_with(&["-Package".to_string(), "Calc_1.0_x64__abc".to_string()])), "{:?}", page.fallback());
}

#[test]
fn an_entry_gone_from_the_registry_starts_nothing() {
    let mut page = Page::new("gone", no_entry);
    page.act(Command::Uninstall(package("Old Tool", "ARP\\User\\X64\\OldTool", "1.0", "", "")));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty());
    assert_eq!(page.removed(), Some(Err(uninstaller::not_registered("Old Tool"))));
}

#[test]
fn stop_waiting_ends_the_wait_for_a_held_uninstaller() {
    let mut page = Page::new("stopwait", old_tool_entry);
    page.runner.hold();
    page.act(Command::Uninstall(package("Old Tool", "ARP\\Machine\\X64\\OldTool", "1.0", "", "")));
    until("waiting", || page.state().installed.removal.is_some_and(|r| r.waiting));
    page.act(Command::StopWaiting);
    until("the uninstall ends", || page.removed().is_some());
    page.runner.release();
    assert_eq!(page.runner.stopped(), 1, "the wait ended early");
}

#[test]
fn after_an_update_or_an_uninstall_the_list_is_read_again() {
    let mut page = Page::new("relist", old_tool_entry);
    page.listed(&list());
    page.runner.prepare(When::Arg("upgrade".into()), 0, "");
    page.act(Command::Update(vlc().update()));
    until("the series ends", || page.series_done());
    page.runner.prepare(When::Arg("list".into()), 0, &table(&[("VLC media player", "VideoLAN.VLC", "3.0.21", "", "winget")]));
    page.host.tell_package_changes();
    until("read again", || page.state().installed.updates().is_empty() && matches!(page.state().installed.listing, Listing::Read { .. }));
    assert_eq!(page.full_lists(), 2, "the update's own check is not a listing");

    page.act(Command::Uninstall(package("Old Tool", "ARP\\Machine\\X64\\OldTool", "1.0", "", "")));
    until("the uninstall ends", || page.removed().is_some());
    page.runner.prepare(When::Arg("list".into()), 0, &table(&[]));
    page.host.tell_package_changes();
    until("read a third time", || page.full_lists() == 3 && page.state().installed.listing != Listing::Reading);
}

/// A made-up product code (never a real product's: the shared
/// uninstaller checks the real registry afterwards).
const FZF_CODE: &str = "{00000118-0000-4E7C-9AAA-000000000118}";

/// fzf from the winget catalog: a machine-wide MSI.
fn fzf() -> Package {
    package("fzf", "junegunn.fzf", "0.56.3", "", "winget")
}

/// `winget list --id junegunn.fzf --exact --details` naming its
/// registry entry `local_id`.
fn fzf_details(local_id: &str) -> String {
    format!("Found fzf [junegunn.fzf]\nVersion: 0.56.3\nPublisher: junegunn\nLocal Identifier: {local_id}\nProduct Code: {FZF_CODE}\nInstaller Category: msi\nInstalled Scope: Machine\n")
}

fn fzf_entry(key: &str) -> Option<uninstaller::Target> {
    (key == format!("HKLM\\{FZF_CODE}")).then(|| uninstaller::Target::Registry { key: key.into(), command: format!("MsiExec.exe /I{FZF_CODE}"), msi_code: FZF_CODE.into() })
}

/// winget fails to run fzf's uninstaller (`code`); its details name
/// its machine-wide entry.
fn winget_fails_fzf(page: &Page, code: i32) {
    page.runner.prepare(When::Arg("uninstall".into()), code, "");
    page.runner.prepare(When::Arg("--details".into()), 0, &fzf_details(&format!("ARP\\Machine\\X64\\{FZF_CODE}")));
}

fn msiexec_x() -> Launch {
    Launch::StartAndWait { program: "MsiExec.exe".into(), args: vec![format!("/X{FZF_CODE}"), "/passive".into(), "/promptrestart".into()] }
}

// Windows only: a registry entry and msiexec.
#[cfg(windows)]
#[test]
fn a_machine_wide_msi_winget_cannot_uninstall_without_admin_rights_runs_its_own_installer_which_asks() {
    let mut page = Page::new("msi-fallback", fzf_entry);
    winget_fails_fzf(&page, UNINSTALL_COMMAND_FAILED);
    page.runner.prepare(When::Arg(format!("/X{FZF_CODE}")), 0, "");
    page.runner.prepare(When::Arg("--exact".into()), NO_PACKAGE_FOUND, "");
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert_eq!(page.winget("uninstall").len(), 1, "winget tried first");
    assert_eq!(
        page.winget("list"),
        [
            vec!["list", "--id", "junegunn.fzf", "--exact", "--details", "--disable-interactivity", "--accept-source-agreements"],
            vec!["list", "--id", "junegunn.fzf", "--exact", "--disable-interactivity", "--accept-source-agreements"],
        ],
        "its registry entry asked for, then checked gone"
    );
    assert_eq!(page.fallback(), [msiexec_x()], "the MSI runs with its own progress window, so it can ask for administrator rights");
    assert_eq!(page.removed(), Some(Ok("fzf was uninstalled.".into())));
    assert_eq!(page.finished_jobs(), [ID], "one queue job");
}

#[test]
fn as_administrator_or_for_another_failure_winget_s_outcome_stands() {
    let failed = |code: i32| Some(Err(format!("fzf could not be uninstalled: {}.", describe(code))));

    let mut page = Page::with("msi-admin", fzf_entry, true);
    winget_fails_fzf(&page, UNINSTALL_COMMAND_FAILED);
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty(), "nothing else runs");
    assert_eq!(page.removed(), failed(UNINSTALL_COMMAND_FAILED));

    let mut page = Page::new("msi-other", fzf_entry);
    winget_fails_fzf(&page, 1603);
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty(), "nothing else runs");
    assert!(!page.winget("list").iter().any(|a| a.contains(&"--details".to_string())), "no entry asked for");
    assert_eq!(page.removed(), failed(1603));
}

#[test]
fn closing_the_administrator_prompt_of_the_fallback_cancels_the_uninstall() {
    let mut page = Page::new("msi-cancel", fzf_entry);
    winget_fails_fzf(&page, UNINSTALL_COMMAND_FAILED);
    page.runner.prepare(When::Arg(format!("/X{FZF_CODE}")), 1602, "");
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert_eq!(page.fallback(), [msiexec_x()]);
    assert_eq!(page.removed(), Some(Err(uninstaller::cancelled("fzf"))));
    assert_eq!(page.winget("list").len(), 1, "a cancelled uninstall is not checked gone");
}

#[test]
fn without_a_machine_wide_entry_the_failure_says_administrator_rights_are_needed() {
    let failed = Some(Err(format!("fzf could not be uninstalled: {}. {}", describe(UNINSTALL_COMMAND_FAILED), tr(ADMIN_HINT))));

    let mut page = Page::new("msi-noentry", no_entry);
    winget_fails_fzf(&page, UNINSTALL_COMMAND_FAILED);
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty(), "the entry is not in the registry");
    assert_eq!(page.removed(), failed);

    let mut page = Page::new("msi-user", fzf_entry);
    page.runner.prepare(When::Arg("uninstall".into()), UNINSTALL_COMMAND_FAILED, "");
    page.runner.prepare(When::Arg("--details".into()), 0, &fzf_details(&format!("ARP\\User\\X64\\{FZF_CODE}")));
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty(), "a per-user entry is not the machine-wide one");
    assert_eq!(page.removed(), failed);

    let mut page = Page::new("msi-nodetails", fzf_entry);
    page.runner.prepare(When::Arg("uninstall".into()), UNINSTALL_COMMAND_FAILED, "");
    page.act(Command::Uninstall(fzf()));
    until("the uninstall ends", || page.removed().is_some());
    assert!(page.fallback().is_empty(), "winget named no entry");
    assert_eq!(page.removed(), failed);
}

#[test]
fn winget_arp_ids_name_their_uninstall_registry_key() {
    assert_eq!(registry_key("ARP\\Machine\\X64\\{ABC}"), Some("HKLM\\{ABC}".into()));
    assert_eq!(registry_key("ARP\\Machine\\X86\\Tool"), Some("HKLM32\\Tool".into()));
    assert_eq!(registry_key("ARP\\User\\X64\\Tool"), Some("HKCU\\Tool".into()));
    assert_eq!(registry_key("VideoLAN.VLC"), None);
    assert_eq!(registry_key("ARP\\Machine\\X64\\"), None);
}

#[test]
fn the_page_offers_the_updates_and_an_uninstall_for_every_package() {
    let mut page = Page::new("draw", no_entry);
    page.runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    page.runner.prepare(When::Arg("list".into()), 0, &list());
    page.act(Command::ListInstalled);
    until("winget is ready and the list read", || matches!(page.state().check, super::super::Check::Known(_)) && matches!(page.state().installed.listing, Listing::Read { .. }));
    let text = page_text(|ui, pc| page.host.ui(ID, ui, pc));
    for words in ["Installed packages", "Update all (2)", "3.0.21", "Old Tool"] {
        assert!(text.contains(words), "the page shows {words:?}: {text}");
    }
    assert_eq!(text.matches("Uninstall").count(), 5, "one per package: {text}");
    assert_eq!(text.lines().filter(|l| *l == "Update").count(), 2);
}

#[test]
fn the_installed_list_names_its_columns() {
    let mut page = Page::new("columns", no_entry);
    page.runner.prepare(When::Arg("--version".into()), 0, "v1.9.25200");
    page.runner.prepare(When::Arg("list".into()), 0, &list());
    page.act(Command::ListInstalled);
    until("winget is ready and the list read", || matches!(page.state().check, super::super::Check::Known(_)) && matches!(page.state().installed.listing, Listing::Read { .. }));
    let text = page_text(|ui, pc| page.host.ui(ID, ui, pc));
    for heading in ["Name", "Id", "Version", "Available"] {
        assert!(text.lines().any(|l| l == heading), "the list has a {heading:?} column: {text}");
    }
}

/// On a real PC with winget, not as administrator: installs junegunn.fzf
/// (a machine-wide MSI) when it is not there, then uninstalls it the way
/// the page does, so the shared uninstaller's fallback runs and the MSI
/// asks for UAC (accept it). Never touches fzf when it was there before.
/// Run by hand: `cargo test real_page_uninstall -- --ignored`.
#[test]
#[ignore = "installs and uninstalls a real package and shows a UAC prompt"]
fn real_page_uninstall_of_a_machine_wide_msi_falls_back_on_its_prompt() {
    let context = AddonContext::system(crate::availability::Availability::this_system());
    let never = AtomicBool::new(false);
    let source = catalog::Sources::on(crate::system::System::Windows).of("winget").expect("winget is registered");
    let id = "junegunn.fzf";
    if source.is_installed(&context, "winget", id, true, &never) != Some(false) {
        eprintln!("{id} was already installed (or winget did not answer): not touched");
        return;
    }
    let logs = std::env::temp_dir().join(format!("upcm-pm-real-uninstall-{}", std::process::id()));
    std::fs::create_dir_all(&logs).unwrap();
    let log = logs.join("install.log");
    let target = Target { catalog: "winget", id, log: &log, accept_agreements: true, pin: &catalog::Pin::default() };
    assert_eq!(source.install(&context, &target, &never, &mut |_| {}), Ran::Exited(0));
    assert_eq!(source.is_installed(&context, "winget", id, true, &never), Some(true));
    let package = Package { name: "fzf".into(), id: id.into(), version: String::new(), available: String::new(), catalog: "winget".into() };
    let uninstaller = Uninstaller::new(context.clone());
    let mut shared = |t: &uninstaller::Target| uninstaller.uninstall("fzf", t, |_| {});
    let elevating = (!AddonContext::is_admin(&context)).then(|| Elevating { entry_of: uninstaller::registry_entry, uninstall: &mut shared });
    let outcome = uninstall_with(&context, source, &package, &logs, true, elevating);
    assert_eq!(outcome, Ok("fzf was uninstalled.".to_string()));
    assert_eq!(source.is_installed(&context, "winget", id, true, &never), Some(false));
    let _ = std::fs::remove_dir_all(&logs);
}
