//! The shared uninstaller: removes an installed program the way Windows
//! lists it, waits for it and every process it starts (until "Stop
//! waiting"), then checks that its entry is gone.
//!
//! - A classic program: the command its uninstall registry entry registered.
//! - A Windows Installer product: `MsiExec.exe /X{code} /passive
//!   /promptrestart`, whatever the entry says. The MSI shows its progress
//!   and asks for administrator rights itself (UAC) when the product is
//!   machine-wide; a closed prompt is a cancelled uninstall (1602).
//! - A Store app (MSIX): its package removed for this account.
//! - A package of one of the system's own sources (Linux: pacman, …): the
//!   source's own command through the process runner, behind `pkexec` when
//!   it is installed for the whole system.
//!
//! Every program starts through the [`AddonContext`]'s executor.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::{AddonContext, Waited};
use crate::availability::SystemFacility;

/// An installed program as Windows lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An uninstall registry entry.
    Registry {
        /// Its view and subkey: "HKLM\\{id}", "HKLM32\\{id}" or "HKCU\\{id}".
        key: String,
        /// The command line it registered (UninstallString; may be empty).
        command: String,
        /// Its Windows Installer product code (empty when it is not one).
        msi_code: String,
    },
    /// A Store package (its full name), removed for this account.
    Msix { package: String },
    /// Packages of one of the system's own sources (Linux), removed or
    /// updated with that source's own command.
    Package {
        /// The source whose command removes or updates them.
        source: PackageSource,
        /// The ids the source's command takes: several of one source and
        /// scope go in one command.
        ids: Vec<String>,
        /// Where they are installed: who runs the command, and which
        /// installation it acts on.
        installation: Installation,
    },
}

/// Where packages of one of the system's own sources (Linux) are installed:
/// whether their command runs as root, and which installation it acts on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Installation {
    /// The whole system's: the command runs as root, through `pkexec`.
    #[default]
    System,
    /// The user's own: the command runs as the user, without `pkexec`.
    User,
    /// A Flatpak installation configured besides those two
    /// (`/etc/flatpak/installations.d`): its id, which the command takes as
    /// `--installation=<id>`, and the name it is shown by. Its command runs
    /// as root.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Named { id: String, name: String },
}

impl Installation {
    /// The user's own: nothing runs as root.
    pub fn is_user(&self) -> bool {
        *self == Installation::User
    }

    /// The name a configured Flatpak installation is shown by; `None` for
    /// the default installations.
    pub fn name(&self) -> Option<&str> {
        match self {
            Installation::Named { name, .. } => Some(name),
            Installation::System | Installation::User => None,
        }
    }

    /// The option `flatpak` takes for it: `--system`, `--user` or
    /// `--installation=<id>`.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn flatpak_option(&self) -> String {
        match self {
            Installation::System => "--system".into(),
            Installation::User => "--user".into(),
            Installation::Named { id, .. } => format!("--installation={id}"),
        }
    }
}

/// The system's own package sources (Linux), each removed and updated with
/// its own command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageSource {
    Pacman,
    /// dpkg's packages, removed and updated with apt.
    Dpkg,
    /// The rpm database's packages, removed and updated with dnf or zypper.
    Rpm,
    Flatpak,
    Snap,
    /// Hand-installed desktop entries: their files go to the trash.
    DesktopEntry,
}

/// What a source's own command does to its packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageWork {
    Remove,
    Update,
}

/// Starts uninstallers and waits for them. Cheap to clone; clones share
/// the "Stop waiting" signal.
#[derive(Clone)]
pub struct Uninstaller {
    ctx: AddonContext,
    stop: Arc<AtomicBool>,
}

impl Uninstaller {
    pub fn new(ctx: AddonContext) -> Self {
        Uninstaller { ctx, stop: Default::default() }
    }

    /// Stops waiting for the running program (it keeps running).
    pub fn stop_waiting(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The "Stop waiting" signal, for a program run with a stop flag of its
    /// own (a Homebrew cask uninstall), which it ends.
    pub fn stop_signal(&self) -> &AtomicBool {
        &self.stop
    }

    /// Waits again for the programs started from now on (clears "Stop waiting").
    pub fn wait_again(&self) {
        self.stop.store(false, Ordering::Relaxed);
    }

    /// Uninstalls `name`; `waiting` is told when the wait for its
    /// uninstaller starts (true) and ends (false). Ok once it is gone.
    pub fn uninstall(&self, name: &str, target: &Target, mut waiting: impl FnMut(bool)) -> Result<(), String> {
        // Without the installed-programs registry nothing could tell the entry
        // is gone (or list the program at all): say so for every kind of
        // target, instead of running an uninstaller and reporting it "still
        // installed".
        if let Some(why) = self.ctx.availability().unavailable_text(SystemFacility::UninstallRegistry) {
            return Err(why);
        }
        let (key, command, msi_code) = match target {
            Target::Msix { package } => {
                let v = system::remove_package(&self.ctx, package)?;
                return if v["ok"].as_bool() == Some(true) {
                    Ok(())
                } else {
                    Err(format!("{name} could not be uninstalled: {}", v["error"].as_str().unwrap_or("unknown error")))
                };
            }
            Target::Package { .. } => return self.run_package(name, PackageWork::Remove, target, waiting),
            Target::Registry { key, command, msi_code } => (key, command, msi_code),
        };
        if command.trim().is_empty() && msi_code.is_empty() {
            return Err(not_registered(name));
        }
        // Windows Installer products: the standard removal, whatever the
        // entry says, with a progress window: an MSI run quietly cannot ask
        // for administrator rights.
        let msi = !msi_code.is_empty() && (command.trim().is_empty() || command.to_lowercase().contains("msiexec"));
        let cmd = if msi {
            format!("MsiExec.exe /X{msi_code} /passive /promptrestart")
        } else {
            command.clone()
        };
        if let Some(why) = missing_program(&cmd) {
            return Err(why.replace("%1", name));
        }
        waiting(true);
        let waited = self.start_and_wait(&cmd).map_err(|e| e.replace("%1", name));
        waiting(false);
        let waited = waited?;
        if msi && matches!(waited, Waited::Finished(Some(MSI_CANCELLED))) {
            return Err(cancelled(name));
        }
        if !system::still_listed(key) {
            return Ok(());
        }
        Err(match waited {
            Waited::Finished(_) => format!("{name} is still installed after its uninstaller closed."),
            Waited::Stopped => format!("Stopped waiting for the uninstaller of {name}."),
            Waited::TimedOut => format!("The uninstaller for {name} was still running after an hour."),
        })
    }

    /// Updates the packages of `target` (a [`Target::Package`]) with their
    /// source's own command; `waiting` is told while it runs, and "Stop
    /// waiting" ends it. Ok once the command succeeded.
    pub fn update(&self, name: &str, target: &Target, waiting: impl FnMut(bool)) -> Result<(), String> {
        self.run_package(name, PackageWork::Update, target, waiting)
    }

    /// Runs the source's command of a [`Target::Package`] through the
    /// context's process runner.
    fn run_package(&self, name: &str, work: PackageWork, target: &Target, mut waiting: impl FnMut(bool)) -> Result<(), String> {
        let Target::Package { source, ids, installation } = target else {
            return Err(crate::availability::not_read_on_this_system());
        };
        waiting(true);
        let result = system::run_package(&self.ctx, work, *source, ids, installation, name, &self.stop);
        waiting(false);
        result
    }

    /// Starts a command line and waits for it and every process it starts,
    /// until "Stop waiting". Errors may hold "%1" for the program's name.
    pub fn start_and_wait(&self, cmd: &str) -> Result<Waited, String> {
        if let Some(why) = missing_program(cmd) {
            return Err(why);
        }
        let (file, params) = split_command(cmd);
        let args = system::split_arguments(&params);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.ctx.start_registered_and_wait(&file, &args, &self.stop)
    }
}

/// Why `name` can't be uninstalled when it registered no uninstaller.
pub fn not_registered(name: &str) -> String {
    format!("{name} did not register an uninstaller with Windows.")
}

/// Windows Installer's exit code for a cancelled uninstall (also a closed
/// administrator prompt).
const MSI_CANCELLED: i32 = 1602;

/// Why `name` is still installed when its uninstaller was cancelled
/// (Windows Installer's 1602: also a closed administrator prompt).
pub fn cancelled(name: &str) -> String {
    format!("{name} was not uninstalled: the uninstall was cancelled.")
}

/// Why a command line can't start because the program it names by path is
/// gone. May hold "%1" for the name of the app that registered it.
pub fn missing_program(cmd: &str) -> Option<String> {
    let (file, _) = split_command(cmd);
    (file.contains('\\') && !std::path::Path::new(&file).exists()).then(|| format!("The uninstaller %1 registered is missing ({file})."))
}

/// Splits a command line into program and arguments; copes with unquoted
/// paths that contain spaces ("C:\Program Files\X\uninst.exe /S").
pub fn split_command(cmd: &str) -> (String, String) {
    let s = cmd.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return (expand_env(&rest[..end]), rest[end + 1..].trim().to_string());
        }
        return (expand_env(rest), String::new());
    }
    let lower = s.to_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(".exe") {
        let end = from + i + 4;
        if end == s.len() || s[end..].starts_with(' ') {
            return (expand_env(&s[..end]), s[end..].trim().to_string());
        }
        from = end;
    }
    match s.split_once(' ') {
        Some((a, b)) => (expand_env(a), b.trim().to_string()),
        None => (expand_env(s), String::new()),
    }
}

/// Expands %VAR% the way the registry's REG_EXPAND_SZ values expect.
pub fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) => {
                let name = &after[..b];
                match std::env::var(name) {
                    Ok(v) if !name.is_empty() => out.push_str(&v),
                    _ => out.push_str(&rest[a..a + b + 2]),
                }
                rest = &after[b + 1..];
            }
            None => {
                out.push_str(&rest[a..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// The uninstall registry entry `key` ("HKLM\{id}", "HKLM32\{id}" or
/// "HKCU\{id}") as a target: the command it registered and, for a Windows
/// Installer product, its product code. `None` when the entry is not there.
pub fn registry_entry(key: &str) -> Option<Target> {
    system::entry(key).map(|(command, msi)| {
        let sub = key.split_once('\\').map(|(_, s)| s).unwrap_or_default();
        let msi_code = if msi && sub.starts_with('{') { sub.to_string() } else { String::new() };
        Target::Registry { key: key.to_string(), command, msi_code }
    })
}

// -------------------------------------------------------------- platform

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
/// Where the programs run as root are found, and the rpm database's front
/// end among them: Installed Apps tells from it whether its rows offer
/// actions and which front end checks for newer versions. The Drivers,
/// Connections and disk readers run their one program as root the same
/// way ([`root_command_in`]).
#[cfg(target_os = "linux")]
pub(crate) use linux::{programs_root, root_command_in, root_program, RpmFrontEnd};
/// The folders only root writes, as messages name them (tests).
#[cfg(all(target_os = "linux", test))]
pub(crate) use linux::ROOT_BIN_DIRS;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;
/// A program run as root through pkexec, the way every Linux source and
/// reader asks for it; on the other systems nothing runs this way.
pub(crate) use system::{root_command, root_program_of, system_root_program};

/// What a message says when pkexec is not on the PC: which package brings
/// it (Debian 12 and Ubuntu 24.04 split it from polkit's own package).
pub(crate) const PKEXEC_MISSING: &str = "pkexec is not installed. It comes with polkit: the \"pkexec\" package on recent Debian and Ubuntu, \"polkit\" on Fedora, openSUSE and Arch";

/// Why a program can't be run as root through pkexec.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotRunnable {
    /// pkexec is not installed (or not on this system).
    NoPkexec,
    /// The program is not in the folders only root writes: what to say
    /// (only Linux looks there).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    NotFound(String),
}

impl std::fmt::Display for NotRunnable {
    /// The reason, without a full stop.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotRunnable::NoPkexec => f.write_str(PKEXEC_MISSING),
            NotRunnable::NotFound(why) => f.write_str(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::availability::Availability;
    use crate::platform::Launch;

    /// The uninstaller of the windowless add-on host, and its test executor.
    fn through_the_host() -> (Uninstaller, Arc<crate::platform::RecordingRunner>) {
        through_the_host_on(Availability::everything())
    }

    /// [`through_the_host`] on a system with `availability`.
    fn through_the_host_on(availability: Availability) -> (Uninstaller, Arc<crate::platform::RecordingRunner>) {
        let (host, runner) = crate::addons::AddonHost::for_tests_having(crate::addons::registry(), &serde_json::json!({}), availability);
        (Uninstaller::new(host.context().clone()), runner)
    }

    fn registry(command: &str, msi_code: &str) -> Target {
        Target::Registry { key: "HKCU\\UPCM-110-NotReallyInstalled".into(), command: command.into(), msi_code: msi_code.into() }
    }

    /// The uninstaller `program` started with `args` and waited for.
    fn program(program: &str, args: &[&str]) -> Launch {
        Launch::StartAndWait { program: program.into(), args: args.iter().map(|a| a.to_string()).collect() }
    }

    #[test]
    fn an_unavailable_uninstall_registry_is_reported_and_nothing_is_started() {
        let (u, runner) = through_the_host_on(Availability::everything_without(&[SystemFacility::UninstallRegistry]));
        let store = Target::Msix { package: "Calc_1.0_x64__abc".into() };
        for target in [registry("uninst.exe /S", ""), store] {
            let mut told = Vec::new();
            let result = u.uninstall("Tool", &target, |w| told.push(w));
            assert_eq!(result, Err("Not available on this system.".into()), "{target:?}");
            assert!(runner.launches().is_empty() && told.is_empty(), "no uninstaller runs and nothing waits for it: {target:?}");
        }
    }

    #[test]
    fn a_registry_entry_runs_the_command_it_registered() {
        let (u, runner) = through_the_host();
        let mut told = Vec::new();
        let result = u.uninstall("Tool", &registry("uninst.exe /S", ""), |w| told.push(w));
        assert_eq!(runner.launches(), vec![program("uninst.exe", &["/S"])]);
        assert_eq!(result, Err("Not launched: test executor.".into()), "the executor's failure is the outcome");
        assert_eq!(told, vec![true, false], "the wait starts and ends");
    }

    // Windows only: registry uninstallers and msiexec.
    #[cfg(windows)]
    #[test]
    fn a_windows_installer_product_is_removed_with_msiexec_x() {
        let (u, runner) = through_the_host();
        let _ = u.uninstall("Msi", &registry("MsiExec.exe /I{ABC}", "{ABC}"), |_| {});
        let _ = u.uninstall("Msi", &registry("", "{DEF}"), |_| {});
        let _ = u.uninstall("Own", &registry("C:\\Windows\\notepad.exe /remove", "{GHI}"), |_| {});
        assert_eq!(
            runner.launches(),
            vec![
                program("MsiExec.exe", &["/X{ABC}", "/passive", "/promptrestart"]),
                program("MsiExec.exe", &["/X{DEF}", "/passive", "/promptrestart"]),
                program("C:\\Windows\\notepad.exe", &["/remove"])
            ],
            "MsiExec /X whatever the entry says, with a progress window so it can ask for administrator rights; an uninstaller of its own runs as registered"
        );
    }

    // Windows only: registry uninstallers and msiexec.
    #[cfg(windows)]
    #[test]
    fn a_windows_installer_product_cancelled_or_whose_prompt_was_closed_is_not_uninstalled() {
        let (u, runner) = through_the_host();
        runner.prepare(crate::platform::When::Arg("/X{ABC}".into()), 1602, "");
        assert_eq!(u.uninstall("Msi", &registry("MsiExec.exe /I{ABC}", "{ABC}"), |_| {}), Err(cancelled("Msi")));
        runner.prepare(crate::platform::When::Arg("/S".into()), 1602, "");
        assert_eq!(u.uninstall("Tool", &registry("uninst.exe /S", ""), |_| {}), Ok(()), "another uninstaller's 1602 means nothing: its entry is gone");
    }

    // Windows only: a registered command line is split as Windows reads it.
    #[cfg(windows)]
    #[test]
    fn a_registered_command_line_is_started_with_each_token_as_written() {
        let (u, runner) = through_the_host();
        let _ = u.uninstall("Tool", &registry(r#"uninst.exe /S /D="C:\Program Files\Tool"  "a \"q\"" """#, ""), |_| {});
        assert_eq!(runner.launches(), vec![program("uninst.exe", &["/S", r#"/D="C:\Program Files\Tool""#, r#"  "a \"q\"""#, r#""""#])]);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_command_line_is_split_at_whitespace_where_windows_rules_do_not_apply() {
        let (u, runner) = through_the_host();
        let _ = u.uninstall("Tool", &registry(r#"uninst.exe /S  /D="C:\Program Files\Tool""#, ""), |_| {});
        assert_eq!(runner.launches(), vec![program("uninst.exe", &["/S", r#"/D="C:\Program"#, r#"Files\Tool""#])]);
    }

    // Windows only: Store packages are removed with PowerShell.
    #[cfg(windows)]
    #[test]
    fn a_store_app_is_removed_for_this_account() {
        let (u, runner) = through_the_host();
        let mut told = Vec::new();
        let result = u.uninstall("Calculator", &Target::Msix { package: "Calc_1.0_x64__abc".into() }, |w| told.push(w));
        let launches = runner.launches();
        let [Launch::Run { program, args, .. }] = &launches[..] else { panic!("one PowerShell run expected, got {launches:?}") };
        assert_eq!(program, "powershell.exe");
        assert!(args.ends_with(&["-Package".to_string(), "Calc_1.0_x64__abc".to_string()]), "{args:?}");
        let script = args.iter().position(|a| a == "-File").map(|i| &args[i + 1]).expect("a script file");
        assert!(script.ends_with(".ps1"), "{script}");
        assert!(result.is_err());
        assert!(told.is_empty(), "nothing to wait for");
    }

    #[cfg(not(windows))]
    #[test]
    fn a_store_app_is_not_removed_where_there_are_no_store_packages() {
        let (u, runner) = through_the_host();
        let result = u.uninstall("Calculator", &Target::Msix { package: "Calc_1.0_x64__abc".into() }, |_| {});
        assert_eq!(result, Err(crate::availability::not_read_on_this_system()));
        assert!(runner.launches().is_empty());
    }

    // Windows only: registry uninstallers and msiexec.
    #[cfg(windows)]
    #[test]
    fn stop_waiting_ends_the_wait_and_the_uninstaller_keeps_running() {
        let (u, runner) = through_the_host();
        runner.hold();
        let told = Arc::new(std::sync::Mutex::new(Vec::new()));
        let job = {
            let (u, told) = (u.clone(), told.clone());
            std::thread::spawn(move || u.uninstall("Tool", &registry("uninst.exe /S", ""), |w| told.lock().unwrap().push(w)))
        };
        runner.wait_for(1);
        assert_eq!(*told.lock().unwrap(), vec![true], "waiting for the uninstaller");
        u.stop_waiting();
        let result = job.join().unwrap();
        runner.release();
        assert_eq!(runner.stopped(), 1, "the wait ended early");
        assert_eq!(result, Ok(()), "its entry is gone");
        assert_eq!(*told.lock().unwrap(), vec![true, false]);

        // The next uninstall waits again.
        u.wait_again();
        let _ = u.uninstall("Tool", &registry("uninst.exe /S", ""), |_| {});
        assert_eq!(runner.stopped(), 1);
    }

    #[test]
    fn a_registered_uninstaller_that_is_gone_starts_nothing() {
        let (u, runner) = through_the_host();
        let result = u.uninstall("Tool", &registry("\"C:\\Definitely\\Not\\Here\\uninst.exe\" /S", ""), |_| {});
        assert_eq!(result, Err("The uninstaller Tool registered is missing (C:\\Definitely\\Not\\Here\\uninst.exe).".into()));
        assert!(runner.launches().is_empty());
    }

    // Linux only: the packages of the system's own sources.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_system_package_is_removed_through_pkexec_and_a_users_own_without_it() {
        let (u, runner) = through_the_host();
        let package = |installation| Target::Package { source: PackageSource::Pacman, ids: vec!["tool".into()], installation };
        let mut told = Vec::new();
        let _ = u.uninstall("Tool", &package(Installation::System), |w| told.push(w));
        let _ = u.uninstall("Tool", &package(Installation::User), |_| {});
        let programs: Vec<String> = runner.launches().into_iter().filter_map(|l| if let Launch::Run { program, .. } = l { Some(program) } else { None }).collect();
        assert_eq!(programs, ["/usr/bin/pkexec", "pacman"], "the user's own runs without root, from their PATH");
        assert_eq!(told, vec![true, false], "the page offers Stop while it runs");
    }

    #[test]
    fn a_registry_entry_that_is_not_there_is_no_target() {
        assert_eq!(registry_entry("HKCU\\UPCM-118-NotReallyInstalled"), None);
        assert_eq!(registry_entry("nowhere"), None);
    }

    #[test]
    fn an_entry_without_an_uninstaller_starts_nothing() {
        let (u, runner) = through_the_host();
        assert_eq!(u.uninstall("Orphan", &registry("  ", ""), |_| {}), Err(not_registered("Orphan")));
        assert!(runner.launches().is_empty());
    }
}
