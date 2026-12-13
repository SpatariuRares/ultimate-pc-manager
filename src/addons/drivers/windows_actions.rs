//! The Windows Drivers adapter's actions: each runs its PowerShell job
//! through the program runner it is handed (the add-on context's), elevated
//! through UAC when it changes something, and turns the job's result into
//! the action's typed outcome in Windows' words.
//!
//! An elevated job asked for a restore point runs the restore-point step in
//! front of its change, in the same job (one UAC prompt); a restore point
//! that could not be made stops the job before anything is changed.
//!
//! Each job runs through the Windows PowerShell helper, as the PowerShell
//! program through the runner's neutral run (or elevated run), so they are
//! also built for tests and checked on every system (through the helper's
//! stand-in); only the Windows adapter (`windows.rs`) uses them.

use crate::addons::drivers::action::{Outcome, PackageRuns, Ran, Search, Told, UpdatesInstalled};
use crate::addons::drivers::engine::{DeviceAction, DriverUpdate};
use crate::addons::drivers::store;
use crate::i18n::{t as tr, tf, tn};
#[cfg(not(test))]
use crate::platform::powershell;
#[cfg(test)]
use test_powershell as powershell;
use crate::platform::ProcessRunner;
use std::sync::atomic::AtomicBool;

/// The PowerShell helper the Drivers tests run their jobs through.
///
/// Every job goes through the helper's stand-in, which keeps the production
/// argument building of a plain run but not of an elevated one: the
/// production elevated run cannot be the one every test uses, because
/// - it exists only on Windows (the system folder's PowerShell, the Windows
///   random generator, the protected result folder in `%windir%\Temp`),
///   while these tests run on every system;
/// - its result is read back only from an envelope carrying the run's
///   secret token, which the elevated bootstrap writes into a folder it
///   creates with an administrators-only ACL; a recording runner (not
///   elevated) cannot create that folder, so it cannot prepare a result;
/// - the script's path and arguments travel only inside the encoded
///   bootstrap, so a test could not read the job it ran from the request.
///
/// So, on Windows, [`test_powershell::production`] runs an action through
/// the production elevated helper, and a test asserts the elevated run
/// Windows really gets (system PowerShell, encoded bootstrap) for it.
#[cfg(test)]
mod test_powershell {
    use crate::platform::ProcessRunner;
    pub use crate::platform::powershell::stand_in::run_script_until;

    #[cfg(windows)]
    thread_local! {
        static PRODUCTION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The stand-in's elevated run, or on Windows inside [`production`] the
    /// production one.
    pub fn run_script_elevated(runner: &dyn ProcessRunner, script: &str, args: &[(&str, &str)]) -> Result<serde_json::Value, String> {
        #[cfg(windows)]
        if PRODUCTION.with(|p| p.get()) {
            return crate::platform::powershell::run_script_elevated(runner, script, args);
        }
        crate::platform::powershell::stand_in::run_script_elevated(runner, script, args)
    }

    /// Runs `action` on this thread with the production elevated helper.
    #[cfg(windows)]
    pub fn production<T>(action: impl FnOnce() -> T) -> T {
        PRODUCTION.with(|p| p.set(true));
        let outcome = action();
        PRODUCTION.with(|p| p.set(false));
        outcome
    }
}

/// Shown when the UAC prompt was dismissed: distinct from a failure.
pub const CANCELLED_TEXT: &str = "drivers.win.cancelled";

/// The restore point step's name in a job's `Steps` argument and result.
const RESTORE_POINT: &str = "restore-point";

/// Creates a restore point of the device-driver-install type in front of
/// the change; one that could not be made ends the job with `ran = false`,
/// before anything is changed.
const RESTORE_STEP: &str = r#"if (($Steps -split ',') -contains 'restore-point') {
  $rp = [ordered]@{ state = 'failed'; drive = $env:SystemDrive; error = '' }
  try {
    $since = (Get-Date).AddMinutes(-1)
    Checkpoint-Computer -Description 'Ultimate PC Manager: driver change' -RestorePointType DEVICE_DRIVER_INSTALL -WarningAction SilentlyContinue -WarningVariable rpWarn -ErrorAction Stop
    $made = @(Get-ComputerRestorePoint | Where-Object { $_.ConvertToDateTime($_.CreationTime) -ge $since }).Count -gt 0
    if ($made) { $rp.state = 'created' }
    elseif (($rpWarn | Out-String) -match '1440|already been created|within the past') { $rp.state = 'recent' }
    else { $rp.error = 'Windows reported no new restore point.' }
  } catch {
    $m = $_.Exception.Message
    if ($m -match 'disabled|turned off|not enabled') { $rp.state = 'off' } else { $rp.error = $m }
  }
  $stepResults['restore-point'] = $rp
  if ($rp.state -ne 'created') {
    ConvertTo-Json -InputObject ([ordered]@{ ok = $true; ran = $false; steps = $stepResults }) -Depth 5 | Out-File -FilePath $Out -Encoding utf8
    return
  }
}"#;

/// Searches Windows Update for driver updates through its COM API and
/// writes what it found (or why it failed) as JSON to `$Out`.
const SEARCH_SCRIPT: &str = r#"param([string]$Out)
$ErrorActionPreference = 'Stop'
$res = [ordered]@{ ok = $false; error = ''; updates = @() }
try {
  $s = New-Object -ComObject Microsoft.Update.Session
  $s.ClientApplicationID = 'Ultimate PC Manager'
  $r = $s.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver'")
  $list = @()
  foreach ($u in $r.Updates) {
    $date = ''
    if ($u.DriverVerDate) { $date = ([datetime]$u.DriverVerDate).ToString('yyyy-MM-dd') }
    $list += [ordered]@{
      Id = [string]$u.Identity.UpdateID; Title = [string]$u.Title; HardwareId = [string]$u.DriverHardwareID
      Model = [string]$u.DriverModel; Provider = [string]$u.DriverProvider; Class = [string]$u.DriverClass
      Date = $date; Size = [double]$u.MaxDownloadSize; BrowseOnly = [bool]$u.BrowseOnly; Downloaded = [bool]$u.IsDownloaded
    }
  }
  $res.updates = $list
  $res.ok = $true
} catch { $res.error = $_.Exception.Message }
ConvertTo-Json -InputObject $res -Depth 5 | Out-File -FilePath $Out -Encoding utf8
"#;

/// Searches Windows Update for driver updates (10–60 s), with normal
/// rights; a set `halt` ends the search's PowerShell at once.
pub fn search_updates(runner: &dyn ProcessRunner, halt: &AtomicBool) -> Search {
    match powershell::run_script_until(runner, SEARCH_SCRIPT, &[], halt) {
        Ok(v) => match parse_search(&v) {
            Ok(found) => Search::Found(found),
            Err(e) => Search::Failed(e),
        },
        Err(e) => Search::Failed(e),
    }
}

/// Downloads and installs the Windows Update driver updates `ids`.
pub fn install_updates(runner: &dyn ProcessRunner, ids: &[String], restore_point: bool) -> Outcome<UpdatesInstalled> {
    elevated(runner, INSTALL_SCRIPT, "install-updates", &[("Ids", &ids.join(","))], restore_point, install_outcome)
}

/// `pnputil /add-driver … /install`; a folder installs every INF in it.
pub fn install_package(runner: &dyn ProcessRunner, path: &str, restore_point: bool) -> Outcome<Told> {
    tool(runner, "inf", path, restore_point)
}

/// `pnputil /delete-driver` for each package; `/uninstall /force` with `force`.
pub fn remove_packages(runner: &dyn ProcessRunner, names: &[String], force: bool, restore_point: bool) -> Outcome<PackageRuns> {
    let args = [("Mode", "delete"), ("Names", &names.join(",")), ("Folder", ""), ("Force", if force { "1" } else { "0" })];
    elevated(runner, STORE_SCRIPT, "delete", &args, restore_point, package_runs)
}

/// `pnputil /export-driver` of each package into `folder`, created first.
pub fn export_packages(runner: &dyn ProcessRunner, names: &[String], folder: &str) -> Outcome<PackageRuns> {
    let args = [("Mode", "export"), ("Names", &names.join(",")), ("Folder", folder), ("Force", "0")];
    elevated(runner, STORE_SCRIPT, "export", &args, false, package_runs)
}

/// pnputil's disable, enable or restart of the device, or Device Manager's
/// rollback to the previous driver.
pub fn device_action(runner: &dyn ProcessRunner, action: DeviceAction, instance_id: &str, restore_point: bool) -> Outcome<Told> {
    tool(runner, device_mode(action), instance_id, restore_point)
}

/// `pnputil /scan-devices`.
pub fn scan_hardware(runner: &dyn ProcessRunner) -> Outcome<Told> {
    tool(runner, "scan", "", false)
}

/// `sc stop` of the kernel driver service.
pub fn unload(runner: &dyn ProcessRunner, service: &str) -> Outcome<Told> {
    tool(runner, "stop", service, false)
}

/// One run of the tool script in `mode` on `arg`.
fn tool(runner: &dyn ProcessRunner, mode: &'static str, arg: &str, restore_point: bool) -> Outcome<Told> {
    elevated(runner, TOOL_SCRIPT, mode, &[("Mode", mode), ("Arg", arg)], restore_point, |v| tool_outcome(mode, v))
}

/// Runs `change` elevated, the restore point step in front of it when
/// `restore_point` is asked; `read` turns the job's result into whether a
/// restart is needed and the action's value.
fn elevated<T>(runner: &dyn ProcessRunner, change: &str, name: &str, args: &[(&str, &str)], restore_point: bool, read: impl FnOnce(&serde_json::Value) -> (bool, T)) -> Outcome<T> {
    let result = if restore_point {
        let steps = format!("{RESTORE_POINT},{name}");
        let mut all = args.to_vec();
        all.push(("Steps", steps.as_str()));
        match powershell::run_script_elevated(runner, &with_restore_point(change), &all) {
            Ok(v) if v["ran"].as_bool() == Some(false) => return Outcome::RestoreRefused(restore_text(&v["steps"][RESTORE_POINT])),
            Ok(v) => {
                let note = v["steps"].get(RESTORE_POINT).map(restore_text);
                Ok((v, note))
            }
            Err(e) => Err(e),
        }
    } else {
        powershell::run_script_elevated(runner, change, args).map(|v| (v, None))
    };
    match result {
        Ok((v, restore_note)) => {
            let (restart, value) = read(&v);
            Outcome::Ran(Ran { restore_note, restart, value })
        }
        Err(e) if e == crate::platform::elevation_cancelled() => Outcome::Cancelled(tr(CANCELLED_TEXT).into()),
        Err(e) => Outcome::Failed(e),
    }
}

/// `change` with the restore point step in front: the `Steps` parameter is
/// added and the step's result lands in the result's `steps`.
pub fn with_restore_point(change: &str) -> String {
    let (param, rest) = change.split_once('\n').unwrap_or((change, ""));
    let param = param.replacen("param([string]$Out,", "param([string]$Out, [string]$Steps,", 1);
    let rest = rest.replacen("ConvertTo-Json -InputObject $res", "$res['steps'] = $stepResults; ConvertTo-Json -InputObject $res", 1);
    format!("{param}\n$stepResults = [ordered]@{{}}\n{RESTORE_STEP}\n{rest}")
}

/// The honest message for the restore point step's result.
fn restore_text(step: &serde_json::Value) -> String {
    let drive = step["drive"].as_str().filter(|d| !d.is_empty()).unwrap_or("C:");
    match step["state"].as_str() {
        Some("created") => tr("drivers.win.restoreCreated").into(),
        Some("off") => tf("drivers.win.restoreOff", &[("drive", &drive)]),
        Some("recent") => tr("drivers.win.restoreRecent").into(),
        _ => match step["error"].as_str().filter(|e| !e.is_empty()) {
            Some(e) => tf("drivers.win.restoreFailedWhy", &[("error", &e)]),
            None => tr("drivers.win.restoreFailed").into(),
        },
    }
}

/// The search script's result: the updates, each with its version read
/// from its title.
fn parse_search(v: &serde_json::Value) -> Result<Vec<DriverUpdate>, String> {
    if v["ok"].as_bool() != Some(true) {
        return Err(v["error"].as_str().unwrap_or("unknown error").to_string());
    }
    let mut list: Vec<DriverUpdate> = serde_json::from_value(v["updates"].clone()).unwrap_or_default();
    for u in &mut list {
        u.version = version_from_title(&u.title);
    }
    Ok(list)
}

/// "ASIX Net Driver Update (4.20.2.0)" → "4.20.2.0";
/// "Intel - System - 10.1.1.42" → "10.1.1.42".
fn version_from_title(t: &str) -> String {
    let t = t.trim();
    if let (Some(a), true) = (t.rfind('('), t.ends_with(')')) {
        let v = &t[a + 1..t.len() - 1];
        if v.chars().all(|c| c.is_ascii_digit() || c == '.') && v.contains('.') {
            return v.to_string();
        }
    }
    let last = t.rsplit([' ', '-']).next().unwrap_or("");
    if last.chars().all(|c| c.is_ascii_digit() || c == '.') && last.contains('.') {
        last.to_string()
    } else {
        String::new()
    }
}

/// The install script's result. Per update, Windows Update's result code:
/// 2 succeeded, 3 succeeded with errors, 4 failed, 5 aborted.
fn install_outcome(v: &serde_json::Value) -> (bool, UpdatesInstalled) {
    if v["ok"].as_bool() != Some(true) {
        let message = tf("drivers.win.installFailed", &[("error", &v["error"].as_str().unwrap_or("unknown error"))]);
        return (false, UpdatesInstalled { installed: Vec::new(), message, error: true });
    }
    let mut installed = Vec::new();
    let mut with_errors = 0;
    let mut failed = Vec::new();
    for it in v["items"].as_array().cloned().unwrap_or_default() {
        let title = it["Title"].as_str().unwrap_or("?");
        match it["Code"].as_i64().unwrap_or(0) {
            code @ (2 | 3) => {
                with_errors += usize::from(code == 3);
                installed.push(it["Id"].as_str().unwrap_or_default().to_string());
            }
            5 => failed.push(tf("drivers.win.aborted", &[("title", &title)])),
            _ => failed.push(format!("{title} (0x{:08x})", it["HResult"].as_i64().unwrap_or(0) as u32)),
        }
    }
    let ok = installed.len();
    let (message, error) = if !failed.is_empty() {
        (tf("drivers.win.installedFailed", &[("count", &ok), ("failed", &failed.join(", "))]), true)
    } else if with_errors > 0 {
        (tn("drivers.win.installedWithErrors", ok as u64, &[("errors", &with_errors)]), false)
    } else {
        (tn("drivers.win.installed", ok as u64, &[]), false)
    };
    (v["reboot"].as_bool() == Some(true), UpdatesInstalled { installed, message, error })
}

/// Downloads and installs the Windows Update driver updates `$Ids` (their
/// identities, comma-separated); per update its result code and HRESULT.
const INSTALL_SCRIPT: &str = r#"param([string]$Out, [string]$Ids)
$ErrorActionPreference = 'Stop'
$res = [ordered]@{ ok = $false; error = ''; reboot = $false; items = @() }
try {
  $want = $Ids -split ','
  $s = New-Object -ComObject Microsoft.Update.Session
  $s.ClientApplicationID = 'Ultimate PC Manager'
  $searcher = $s.CreateUpdateSearcher()
  $col = New-Object -ComObject Microsoft.Update.UpdateColl
  $missing = @()
  foreach ($id in $want) {
    # The clicked offer's identity is looked up directly.
    $r = $searcher.Search("UpdateID='$id' and IsInstalled=0")
    if ($r.Updates.Count -eq 0) { $missing += $id; continue }
    $u = $r.Updates.Item(0)
    if (-not $u.EulaAccepted) { $u.AcceptEula() }
    [void]$col.Add($u)
  }
  if ($missing.Count -gt 0) {
    # Only an identity that is no longer valid searches all driver updates again.
    $r = $searcher.Search("IsInstalled=0 and Type='Driver'")
    foreach ($u in $r.Updates) {
      if ($missing -contains $u.Identity.UpdateID) {
        if (-not $u.EulaAccepted) { $u.AcceptEula() }
        [void]$col.Add($u)
      }
    }
  }
  if ($col.Count -eq 0) { throw 'Windows Update no longer offers the selected updates.' }
  $d = $s.CreateUpdateDownloader(); $d.Updates = $col; [void]$d.Download()
  $i = $s.CreateUpdateInstaller(); $i.Updates = $col; $ir = $i.Install()
  $items = @()
  for ($k = 0; $k -lt $col.Count; $k++) {
    $x = $ir.GetUpdateResult($k)
    $items += [ordered]@{ Id = [string]$col.Item($k).Identity.UpdateID; Title = [string]$col.Item($k).Title; Code = [int]$x.ResultCode; HResult = [int]$x.HResult }
  }
  $res.items = $items
  $res.reboot = [bool]$ir.RebootRequired
  $res.ok = $true
} catch { $res.error = $_.Exception.Message }
ConvertTo-Json -InputObject $res -Depth 5 | Out-File -FilePath $Out -Encoding utf8
"#;

/// The tool script's mode for a driver rollback.
const ROLLBACK_MODE: &str = "rollback-device";
/// Win32 `ERROR_NO_MORE_ITEMS`: what `DiRollbackDriver` reports for a device
/// without a backup driver.
const ERROR_NO_MORE_ITEMS: i64 = 259;
/// What a rollback says when Windows keeps no previous driver for the device.
pub const NO_PREVIOUS_DRIVER: &str = "drivers.win.noPreviousDriver";

/// The tool script's result for `mode`. pnputil: 0 done, 3010 done but
/// restart needed, 259 nothing newer to install. sc: 0 asked, 1062 not
/// started, 1052 refused, 1051 has dependents.
fn tool_outcome(mode: &str, v: &serde_json::Value) -> (bool, Told) {
    if v["ok"].as_bool() != Some(true) {
        let message = v["error"].as_str().unwrap_or("unknown error").to_string();
        return (false, Told { message, error: true, output: String::new() });
    }
    let code = v["code"].as_i64().unwrap_or(0);
    let output = v["output"].as_str().unwrap_or_default();
    let device = matches!(mode, "disable-device" | "enable-device" | "restart-device" | ROLLBACK_MODE);
    let (message, error): (String, bool) = match (mode, code) {
        (ROLLBACK_MODE, ERROR_NO_MORE_ITEMS) => (tr(NO_PREVIOUS_DRIVER).into(), true),
        _ if device && code == 0 => (tr("drivers.win.done").into(), false),
        _ if device && code == 3010 => (tr("drivers.win.restartToFinish").into(), false),
        _ if device => (tf("drivers.win.refused", &[("why", &refusal_reason(output, code))]), true),
        (_, 3010) => (tr("drivers.win.doneRestart").into(), false),
        ("inf", 0) => (tr("drivers.win.infInstalled").into(), false),
        ("inf", 259) => (tr("drivers.win.infNotNeeded").into(), false),
        ("scan", 0) => (tr("drivers.win.scanFinished").into(), false),
        ("stop", 0) => (tr("drivers.win.unloadAsked").into(), false),
        ("stop", 1062) => (tr("drivers.win.notLoaded").into(), false),
        ("stop", 1052) => (tr("drivers.win.refusedUnload").into(), true),
        ("stop", 1051) => (tr("drivers.win.dependents").into(), true),
        (_, c) => (tf("drivers.win.finishedWithCode", &[("code", &c)]), true),
    };
    (code == 3010, Told { message, error, output: output.to_string() })
}

/// Why pnputil refused: the last line it printed (it ends with the
/// reason, for example "Access is denied."), or its exit code.
fn refusal_reason(output: &str, code: i64) -> String {
    match output.lines().map(str::trim).rev().find(|l| !l.is_empty()) {
        Some(line) => line.to_string(),
        None => format!("pnputil exited with code {code}."),
    }
}

// ===================================================================
// The tool script (#212): installing a driver package, the device
// actions, the hardware scan and the unload, one mode each.
// ===================================================================

/// The tool script's mode for a device action (also the change's name in a
/// job's `Steps` argument).
fn device_mode(action: DeviceAction) -> &'static str {
    match action {
        DeviceAction::Disable => "disable-device",
        DeviceAction::Enable => "enable-device",
        DeviceAction::Restart => "restart-device",
        DeviceAction::Rollback => ROLLBACK_MODE,
    }
}

/// The elevated tool script, one `Mode` per action on `Arg`: `inf` adds and
/// installs a driver package (pnputil), `disable-device`, `enable-device`
/// and `restart-device` act on the device (pnputil), `rollback-device`
/// calls Device Manager's `DiRollbackDriver` from memory, `scan` looks for
/// hardware changes (pnputil) and `stop` unloads a kernel driver (sc).
/// Every tool is called by its absolute System32 path.
const TOOL_SCRIPT: &str = r#"param([string]$Out, [string]$Mode, [string]$Arg)
$pnputil = Join-Path ([Environment]::SystemDirectory) 'pnputil.exe'
$sc = Join-Path ([Environment]::SystemDirectory) 'sc.exe'
$res = [ordered]@{ ok = $false; error = ''; code = 0; output = '' }
try {
  switch ($Mode) {
    'inf' {
      if (Test-Path -LiteralPath $Arg -PathType Container) {
        $o = & $pnputil /add-driver (Join-Path $Arg '*.inf') /subdirs /install 2>&1
      } else {
        $o = & $pnputil /add-driver $Arg /install 2>&1
      }
    }
    'scan' { $o = & $pnputil /scan-devices 2>&1 }
    'disable-device' { $o = & $pnputil /disable-device $Arg 2>&1 }
    'enable-device' { $o = & $pnputil /enable-device $Arg 2>&1 }
    'restart-device' { $o = & $pnputil /restart-device $Arg 2>&1 }
    'rollback-device' {
      # Device Manager's own rollback (DiRollbackDriver), called from a dynamic
      # assembly that lives only in memory: no file is written and nothing is
      # compiled to disk. Both DLLs are loaded by their System32 path.
      $newdev = Join-Path ([Environment]::SystemDirectory) 'newdev.dll'
      $setupapi = Join-Path ([Environment]::SystemDirectory) 'setupapi.dll'
      $asm = [AppDomain]::CurrentDomain.DefineDynamicAssembly((New-Object Reflection.AssemblyName 'UpcmRollback'), [Reflection.Emit.AssemblyBuilderAccess]::Run)
      $tb = $asm.DefineDynamicModule('UpcmRollback').DefineType('Native', 'Public,Class,Sealed,Abstract')
      $import = [Runtime.InteropServices.DllImportAttribute]
      $fields = [Reflection.FieldInfo[]]@($import.GetField('SetLastError'), $import.GetField('ExactSpelling'), $import.GetField('CharSet'))
      $imports = @(
        @('SetupDiCreateDeviceInfoList', $setupapi, [IntPtr], [Type[]]@([IntPtr], [IntPtr])),
        @('SetupDiOpenDeviceInfoW', $setupapi, [bool], [Type[]]@([IntPtr], [string], [IntPtr], [uint32], [byte[]])),
        @('SetupDiDestroyDeviceInfoList', $setupapi, [bool], [Type[]]@([IntPtr])),
        @('DiRollbackDriver', $newdev, [bool], [Type[]]@([IntPtr], [byte[]], [IntPtr], [uint32], [int].MakeByRefType()))
      )
      foreach ($i in $imports) {
        $m = $tb.DefineMethod($i[0], 'Public,Static', $i[2], $i[3])
        $m.SetCustomAttribute((New-Object Reflection.Emit.CustomAttributeBuilder($import.GetConstructor([Type[]]@([string])), @([string]$i[1]), $fields, @($true, $true, [Runtime.InteropServices.CharSet]::Unicode))))
      }
      $n = $tb.CreateType()
      # SP_DEVINFO_DATA: cbSize is 28 bytes in a 32-bit process and 32 in a 64-bit one.
      $data = New-Object byte[] ([IntPtr]::Size + 24)
      [BitConverter]::GetBytes([uint32]$data.Length).CopyTo($data, 0)
      $set = $n::SetupDiCreateDeviceInfoList([IntPtr]::Zero, [IntPtr]::Zero)
      $err = 0; $reboot = 0; $failed = $false
      if ($set -eq [IntPtr](-1)) { $failed = $true; $err = [Runtime.InteropServices.Marshal]::GetLastWin32Error() }
      else {
        try {
          if (-not $n::SetupDiOpenDeviceInfoW($set, $Arg, [IntPtr]::Zero, 0, $data)) { $failed = $true; $err = [Runtime.InteropServices.Marshal]::GetLastWin32Error() }
          # ROLLBACK_FLAG_NO_UI is 0x00000001 (newdev.h).
          elseif (-not $n::DiRollbackDriver($set, $data, [IntPtr]::Zero, 1, [ref]$reboot)) { $failed = $true; $err = [Runtime.InteropServices.Marshal]::GetLastWin32Error() }
        } finally { [void]$n::SetupDiDestroyDeviceInfoList($set) }
      }
      # A failure is never shown as success, even when Windows left no error code.
      if ($failed -and $err -eq 0) { $err = 31 }
      if ($err -ne 0) { $rc = $err; $o = (New-Object ComponentModel.Win32Exception($err)).Message }
      elseif ($reboot -ne 0) { $rc = 3010; $o = 'Restart Windows to finish.' }
      else { $rc = 0; $o = 'The previous driver was restored.' }
    }
    'stop' { $o = & $sc stop $Arg 2>&1 }
    default { throw "Unknown mode $Mode" }
  }
  if ($null -ne $rc) { $res.code = $rc } else { $res.code = $LASTEXITCODE }
  $res.output = ($o | Out-String).Trim()
  $res.ok = $true
} catch { $res.error = $_.Exception.Message }
ConvertTo-Json -InputObject $res -Depth 5 | Out-File -FilePath $Out -Encoding utf8
"#;

// ===================================================== driver store (#213)
// The store script and the reading of its result: removing and backing up
// driver store packages with pnputil.

/// The driver store jobs: `Mode` is `delete` (`pnputil /delete-driver`, with
/// `/uninstall /force` only when `Force` is `1`) or `export`
/// (`pnputil /export-driver` into `Folder`, created first). `Names` are the
/// packages' published names, comma separated. pnputil is called by its
/// absolute System32 path; one entry per package comes back.
const STORE_SCRIPT: &str = r#"param([string]$Out, [string]$Mode, [string]$Names, [string]$Folder, [string]$Force)
$pnputil = Join-Path ([Environment]::SystemDirectory) 'pnputil.exe'
$res = [ordered]@{ ok = $false; error = ''; items = @() }
try {
  if ($Mode -notin 'delete', 'export') { throw "Unknown mode $Mode" }
  if ($Mode -eq 'export') { [void](New-Item -ItemType Directory -Path $Folder -Force) }
  $items = @()
  foreach ($name in ($Names -split ',')) {
    if ($Mode -eq 'export') { $o = & $pnputil /export-driver $name $Folder 2>&1 }
    elseif ($Force -eq '1') { $o = & $pnputil /delete-driver $name /uninstall /force 2>&1 }
    else { $o = & $pnputil /delete-driver $name 2>&1 }
    $items += [ordered]@{ name = $name; code = [int]$LASTEXITCODE; output = ($o | Out-String).Trim() }
  }
  $res.items = $items
  $res.ok = $true
} catch { $res.error = $_.Exception.Message }
ConvertTo-Json -InputObject $res -Depth 5 | Out-File -FilePath $Out -Encoding utf8
"#;

/// pnputil's exit code for "done, a restart finishes it".
const RESTART_CODE: i64 = 3010;

/// Reads a store job's result: one run per package, in the order run, and
/// whether one needs a restart. pnputil finished a package with 0 or 3010;
/// any other code fails it with pnputil's own reason.
fn package_runs(v: &serde_json::Value) -> (bool, PackageRuns) {
    if v["ok"].as_bool() != Some(true) {
        return (false, Err(v["error"].as_str().filter(|e| !e.is_empty()).unwrap_or("unknown error").to_string()));
    }
    let items = v["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut restart = false;
    let runs = items
        .iter()
        .map(|i| {
            let code = i["code"].as_i64().unwrap_or(-1);
            restart |= code == RESTART_CODE;
            let result = match code {
                0 | RESTART_CODE => Ok(()),
                _ => Err(store_reason(i["output"].as_str().unwrap_or_default(), code)),
            };
            store::PackageRun { name: i["name"].as_str().unwrap_or_default().to_string(), result }
        })
        .collect();
    (restart, Ok(runs))
}

/// pnputil's own words for a failed package: its "Failed …" line without
/// the head, else the last line it wrote, else its exit code.
fn store_reason(output: &str, code: i64) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let line = lines.iter().find(|l| l.to_lowercase().starts_with("failed")).or(lines.last());
    match line {
        Some(l) => l.split_once(": ").filter(|(head, _)| head.to_lowercase().starts_with("failed")).map_or(*l, |(_, rest)| rest).trim_end_matches('.').to_string(),
        None => format!("pnputil returned code {code}"),
    }
}

#[cfg(test)]
mod tests;

// ===================================================================
// Tests of the tool script (#212), moved from the shared engine.
// ===================================================================

#[cfg(test)]
mod tool_script_tests;
