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
use crate::addons::plural;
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
pub const CANCELLED_TEXT: &str = "Cancelled at the Windows prompt: nothing was changed.";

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
        Err(e) if e == crate::platform::elevation_cancelled() => Outcome::Cancelled(CANCELLED_TEXT.into()),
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
        Some("created") => "Restore point created.".into(),
        Some("off") => format!("System Restore is off on drive {drive}."),
        Some("recent") => "Windows already created a restore point in the last 24 hours.".into(),
        _ => match step["error"].as_str().filter(|e| !e.is_empty()) {
            Some(e) => format!("The restore point could not be created: {e}"),
            None => "The restore point could not be created.".into(),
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
        let message = format!("Install failed: {}", v["error"].as_str().unwrap_or("unknown error"));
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
            5 => failed.push(format!("{title} (aborted)")),
            _ => failed.push(format!("{title} (0x{:08x})", it["HResult"].as_i64().unwrap_or(0) as u32)),
        }
    }
    let ok = installed.len();
    let (message, error) = if !failed.is_empty() {
        (format!("Installed {ok}; failed: {}", failed.join(", ")), true)
    } else if with_errors > 0 {
        (format!("Installed {} ({with_errors} with errors).", plural(ok, "driver update")), false)
    } else {
        (format!("Installed {}.", plural(ok, "driver update")), false)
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
pub const NO_PREVIOUS_DRIVER: &str = "No previous driver is kept for this device.";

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
        (ROLLBACK_MODE, ERROR_NO_MORE_ITEMS) => (NO_PREVIOUS_DRIVER.into(), true),
        _ if device && code == 0 => ("Done.".into(), false),
        _ if device && code == 3010 => ("Restart Windows to finish.".into(), false),
        _ if device => (format!("Windows refused: {}", refusal_reason(output, code)), true),
        (_, 3010) => ("Done. Restart Windows to finish.".into(), false),
        ("inf", 0) => ("Driver package installed.".into(), false),
        ("inf", 259) => ("The package was added, but no device needed it (its driver is not newer or does not match).".into(), false),
        ("scan", 0) => ("Hardware scan finished.".into(), false),
        ("stop", 0) => ("The driver was asked to unload.".into(), false),
        ("stop", 1062) => ("The driver is not loaded.".into(), false),
        ("stop", 1052) => ("The driver refused to unload; it stays loaded until Windows restarts.".into(), true),
        ("stop", 1051) => ("Not unloaded: other drivers depend on it.".into(), true),
        (_, c) => (format!("Finished with code {c}. See the output below."), true),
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
mod tests {
    use super::*;
    use crate::addons::drivers::store::PackageRun;
    use crate::platform::{AddonContext, Launch, RecordingRunner, When};
    use std::sync::Arc;

    fn runner() -> Arc<RecordingRunner> {
        AddonContext::recording().1
    }

    /// The runner answers the first launch with this JSON result, written
    /// to the file PowerShell is given after `-Out`.
    pub(super) fn answering(result: serde_json::Value) -> Arc<RecordingRunner> {
        let runner = runner();
        runner.prepare_file(When::Nth(0), "-Out", 0, &result.to_string());
        runner
    }

    /// One PowerShell job as the runner was asked to run it: with
    /// administrator rights or not, its script and its named arguments.
    #[derive(Debug, PartialEq)]
    pub(super) struct Job {
        elevated: bool,
        script: String,
        args: Vec<(String, String)>,
    }

    pub(super) fn job(script: &str, args: &[(&str, &str)], elevated: bool) -> Job {
        Job { elevated, script: script.into(), args: args.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
    }

    /// Runs `action` with `runner` and returns its outcome and the one job
    /// it ran, read from the run (or elevated run) of the PowerShell
    /// program the runner recorded; the script is read while PowerShell
    /// "runs", since it is deleted afterwards.
    pub(super) fn with_job<T: Send + 'static>(runner: Arc<RecordingRunner>, action: impl FnOnce(&dyn ProcessRunner) -> T + Send + 'static) -> (T, Job) {
        runner.hold();
        let worker = {
            let runner = runner.clone();
            std::thread::spawn(move || action(runner.as_ref()))
        };
        runner.wait_for(1);
        let launches = runner.launches();
        let (elevated, program, args) = match &launches[..] {
            [Launch::Run { program, args, .. }] => (false, program.clone(), args.clone()),
            [Launch::RunElevated { program, args }] => (true, program.clone(), args.clone()),
            other => panic!("one PowerShell run expected, got {other:?}"),
        };
        let script = std::fs::read_to_string(&args[7]);
        runner.release();
        let outcome = worker.join().unwrap();
        assert_eq!(program, "powershell.exe");
        assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]);
        assert_eq!(args[8], "-Out");
        let script = script.expect("the script is written while PowerShell runs");
        let named = args[10..].chunks(2).map(|kv| (kv[0].trim_start_matches('-').to_string(), kv[1].clone())).collect();
        (outcome, Job { elevated, script: script.trim_start_matches('\u{feff}').into(), args: named })
    }

    fn ran<T>(value: T, restart: bool) -> Outcome<T> {
        Outcome::Ran(Ran { restore_note: None, restart, value })
    }

    fn told(message: &str, error: bool, output: &str) -> Told {
        Told { message: message.into(), error, output: output.into() }
    }

    fn tool_done(code: i64, output: &str) -> serde_json::Value {
        serde_json::json!({ "ok": true, "error": "", "code": code, "output": output })
    }

    // ------------------------------------------------------------ search

    #[test]
    fn a_search_runs_the_search_script_with_normal_rights_and_reads_each_update_with_its_version() {
        let runner = answering(serde_json::json!({ "ok": true, "error": "", "updates": [
            { "Id": "u1", "Title": "ASIX Net Driver Update (4.20.2.0)", "HardwareId": "USB\\VID_0B95", "Provider": "ASIX", "BrowseOnly": true }
        ] }));
        let (search, ran) = with_job(runner, |ps| search_updates(ps, &AtomicBool::new(false)));
        let Search::Found(found) = search else { panic!("found") };
        assert_eq!(ran, job(SEARCH_SCRIPT, &[], false));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].id.as_str(), found[0].version.as_str(), found[0].hardware_id.as_str()), ("u1", "4.20.2.0", "USB\\VID_0B95"));
        assert!(found[0].browse_only);
    }

    #[test]
    fn version_in_title() {
        assert_eq!(version_from_title("ASIX Net Driver Update (4.20.2.0)"), "4.20.2.0");
        assert_eq!(version_from_title("Intel - System - 10.1.1.42"), "10.1.1.42");
        assert_eq!(version_from_title("Realtek Semiconductor Corp. - Extension"), "");
    }

    #[test]
    fn a_search_with_no_updates_finds_an_empty_list() {
        let runner = answering(serde_json::json!({ "ok": true, "error": "", "updates": [] }));
        assert!(matches!(search_updates(runner.as_ref(), &AtomicBool::new(false)), Search::Found(found) if found.is_empty()));
    }

    #[test]
    fn the_search_script_asks_windows_update_for_driver_updates_not_installed() {
        assert!(SEARCH_SCRIPT.starts_with("param([string]$Out)"));
        assert!(SEARCH_SCRIPT.contains("CreateUpdateSearcher().Search(\"IsInstalled=0 and Type='Driver'\")"));
    }

    #[test]
    fn a_search_windows_update_refuses_or_that_cannot_start_is_a_failure() {
        let runner = answering(serde_json::json!({ "ok": false, "error": "0x8024402c", "updates": [] }));
        assert!(matches!(search_updates(runner.as_ref(), &AtomicBool::new(false)), Search::Failed(e) if e == "0x8024402c"));
        let runner = super::tests::runner();
        runner.answer("PowerShell is missing");
        assert!(matches!(search_updates(runner.as_ref(), &AtomicBool::new(false)), Search::Failed(e) if e == "PowerShell is missing"));
    }

    #[test]
    fn a_running_search_ends_when_the_add_on_halts() {
        let runner = runner();
        runner.hold();
        let halt = Arc::new(AtomicBool::new(false));
        let search = {
            let (runner, halt) = (runner.clone(), halt.clone());
            std::thread::spawn(move || search_updates(runner.as_ref(), &halt))
        };
        runner.wait_for(1);
        halt.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(search.join().unwrap(), Search::Failed(e) if e == crate::platform::STOPPED));
        assert_eq!(runner.stopped(), 1, "the search's PowerShell was ended");
        assert!(matches!(&runner.launches()[..], [Launch::Run { program, .. }] if program == "powershell.exe"));
    }

    // -------------------------------------------- the elevated skeleton

    #[test]
    fn a_dismissed_administrator_prompt_is_cancelled_and_a_launch_failure_is_a_failure() {
        let runner = runner();
        runner.answer(crate::platform::elevation_cancelled());
        assert_eq!(scan_hardware(runner.as_ref()), Outcome::Cancelled("Cancelled at the Windows prompt: nothing was changed.".into()));
        assert_eq!(install_updates(runner.as_ref(), &["u1".into()], true), Outcome::Cancelled(CANCELLED_TEXT.into()));
        let runner = super::tests::runner();
        runner.answer("The system cannot find the file specified.");
        assert_eq!(unload(runner.as_ref(), "acme"), Outcome::Failed("The system cannot find the file specified.".into()));
    }

    #[test]
    fn a_restore_point_runs_in_front_of_the_change_in_the_same_elevated_job() {
        let runner = answering(serde_json::json!({ "ok": true, "ran": true, "code": 0, "output": "Added.", "steps": { "restore-point": { "state": "created", "drive": "C:" } } }));
        let (outcome, ran_job) = with_job(runner, |ps| install_package(ps, r"C:\drv\x.inf", true));
        assert_eq!(ran_job, job(&with_restore_point(TOOL_SCRIPT), &[("Mode", "inf"), ("Arg", r"C:\drv\x.inf"), ("Steps", "restore-point,inf")], true));
        assert_eq!(outcome, Outcome::Ran(Ran { restore_note: Some("Restore point created.".into()), restart: false, value: told("Driver package installed.", false, "Added.") }));
    }

    #[test]
    fn a_restore_point_that_could_not_be_made_refuses_the_change_and_says_why() {
        for (step, why) in [
            (serde_json::json!({ "state": "off", "drive": "D:" }), "System Restore is off on drive D:."),
            (serde_json::json!({ "state": "recent" }), "Windows already created a restore point in the last 24 hours."),
            (serde_json::json!({ "state": "failed", "error": "Access denied" }), "The restore point could not be created: Access denied"),
            (serde_json::json!({ "state": "failed" }), "The restore point could not be created."),
        ] {
            let runner = answering(serde_json::json!({ "ok": true, "ran": false, "steps": { "restore-point": step } }));
            let outcome = device_action(runner.as_ref(), DeviceAction::Disable, "PCI\\X", true);
            assert_eq!(outcome, Outcome::RestoreRefused(why.into()));
        }
    }

    #[test]
    fn the_restore_point_step_is_spliced_after_the_param_line_and_its_result_is_kept() {
        let script = with_restore_point(TOOL_SCRIPT);
        let mut lines = script.lines();
        assert_eq!(lines.next(), Some("param([string]$Out, [string]$Steps, [string]$Mode, [string]$Arg)"));
        assert_eq!(lines.next(), Some("$stepResults = [ordered]@{}"));
        assert!(script.contains("Checkpoint-Computer") && script.contains("-RestorePointType DEVICE_DRIVER_INSTALL"));
        assert!(script.contains("$res['steps'] = $stepResults; ConvertTo-Json -InputObject $res"));
        assert!(script.find("Checkpoint-Computer") < script.find("$pnputil /add-driver"), "the restore point comes first");
    }

    // --------------------------------------------------- install updates

    #[test]
    fn installing_updates_runs_the_install_script_elevated_with_the_ids_and_reads_each_result() {
        let runner = answering(serde_json::json!({ "ok": true, "error": "", "reboot": true, "items": [
            { "Id": "a", "Title": "A", "Code": 2, "HResult": 0 },
            { "Id": "b", "Title": "B", "Code": 4, "HResult": -2145124318 },
            { "Id": "c", "Title": "C", "Code": 5, "HResult": 0 }
        ] }));
        let (outcome, ran_job) = with_job(runner, |ps| install_updates(ps, &["a".into(), "b".into(), "c".into()], false));
        assert_eq!(ran_job, job(INSTALL_SCRIPT, &[("Ids", "a,b,c")], true));
        let value = UpdatesInstalled { installed: vec!["a".into()], message: "Installed 1; failed: B (0x80240022), C (aborted)".into(), error: true };
        assert_eq!(outcome, ran(value, true));
    }

    #[test]
    fn installed_updates_say_how_many_and_how_many_had_errors() {
        let runner = answering(serde_json::json!({ "ok": true, "reboot": false, "items": [{ "Id": "a", "Code": 2 }, { "Id": "b", "Code": 3 }] }));
        let value = UpdatesInstalled { installed: vec!["a".into(), "b".into()], message: "Installed 2 driver updates (1 with errors).".into(), error: false };
        assert_eq!(install_updates(runner.as_ref(), &["a".into(), "b".into()], false), ran(value, false));
        let runner = answering(serde_json::json!({ "ok": false, "error": "Windows Update no longer offers the selected updates." }));
        let value = UpdatesInstalled { installed: Vec::new(), message: "Install failed: Windows Update no longer offers the selected updates.".into(), error: true };
        assert_eq!(install_updates(runner.as_ref(), &["a".into()], false), ran(value, false));
    }

    #[test]
    fn one_installed_update_is_singular_and_an_install_that_could_not_start_is_a_failure() {
        let runner = answering(serde_json::json!({ "ok": true, "items": [{ "Id": "a", "Title": "A", "Code": 2, "HResult": 0 }] }));
        let value = UpdatesInstalled { installed: vec!["a".into()], message: "Installed 1 driver update.".into(), error: false };
        assert_eq!(install_updates(runner.as_ref(), &["a".into()], false), ran(value, false));
        let runner = super::tests::runner();
        runner.answer("PowerShell finished without a result.");
        assert_eq!(install_updates(runner.as_ref(), &["a".into()], false), Outcome::Failed("PowerShell finished without a result.".into()));
    }

    #[test]
    fn the_install_script_looks_the_identity_up_and_searches_all_again_only_for_one_no_longer_valid() {
        let direct = INSTALL_SCRIPT.find("UpdateID='$id'").expect("a lookup by identity");
        let all = INSTALL_SCRIPT.find("Type='Driver'").expect("the full search");
        assert!(direct < all, "the identity comes first");
        assert!(INSTALL_SCRIPT.contains("if ($missing.Count -gt 0)"), "the full search only runs for what was not found");
        assert!(INSTALL_SCRIPT.contains("Windows Update no longer offers the selected updates."), "the failure message is unchanged");
    }

    #[test]
    fn installing_updates_with_a_restore_point_names_both_steps() {
        let runner = answering(serde_json::json!({ "ok": true, "ran": true, "reboot": false, "items": [], "steps": { "restore-point": { "state": "created" } } }));
        let (_, ran_job) = with_job(runner, |ps| install_updates(ps, &["a".into()], true));
        assert_eq!(ran_job, job(&with_restore_point(INSTALL_SCRIPT), &[("Ids", "a"), ("Steps", "restore-point,install-updates")], true));
    }

    // ------------------------------------------------- tool script jobs

    #[test]
    fn a_driver_package_is_added_with_the_tool_script_and_its_codes_are_told() {
        let runner = answering(tool_done(259, "No newer"));
        let (outcome, ran_job) = with_job(runner, |ps| install_package(ps, r"C:\drv", false));
        assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", "inf"), ("Arg", r"C:\drv")], true));
        assert_eq!(outcome, ran(told("The package was added, but no device needed it (its driver is not newer or does not match).", false, "No newer"), false));
        let runner = answering(tool_done(3010, ""));
        assert_eq!(install_package(runner.as_ref(), "x.inf", false), ran(told("Done. Restart Windows to finish.", false, ""), true));
        let runner = answering(serde_json::json!({ "ok": false, "error": "Unknown mode inf" }));
        assert_eq!(install_package(runner.as_ref(), "x.inf", false), ran(told("Unknown mode inf", true, ""), false));
    }

    #[test]
    fn each_device_action_runs_its_pnputil_mode_on_the_device() {
        for (action, mode) in [(DeviceAction::Disable, "disable-device"), (DeviceAction::Enable, "enable-device"), (DeviceAction::Restart, "restart-device"), (DeviceAction::Rollback, "rollback-device")] {
            let runner = answering(tool_done(0, "ok"));
            let (outcome, ran_job) = with_job(runner, move |ps| device_action(ps, action, r"PCI\VEN_10DE", false));
            assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", mode), ("Arg", r"PCI\VEN_10DE")], true));
            assert_eq!(outcome, ran(told("Done.", false, "ok"), false), "{action:?}");
        }
    }

    #[test]
    fn a_device_action_tells_a_restart_a_refusal_and_a_rollback_without_a_previous_driver() {
        let runner = answering(tool_done(3010, ""));
        assert_eq!(device_action(runner.as_ref(), DeviceAction::Restart, "X", false), ran(told("Restart Windows to finish.", false, ""), true));
        let runner = answering(tool_done(5, "Disabling device failed.\nAccess is denied.\n"));
        assert_eq!(device_action(runner.as_ref(), DeviceAction::Disable, "X", false), ran(told("Windows refused: Access is denied.", true, "Disabling device failed.\nAccess is denied.\n"), false));
        let runner = answering(tool_done(5, ""));
        assert_eq!(device_action(runner.as_ref(), DeviceAction::Enable, "X", false), ran(told("Windows refused: pnputil exited with code 5.", true, ""), false));
        let runner = answering(tool_done(259, ""));
        assert_eq!(device_action(runner.as_ref(), DeviceAction::Rollback, "X", false), ran(told(NO_PREVIOUS_DRIVER, true, ""), false));
    }

    #[test]
    fn a_scan_asks_pnputil_elevated_and_never_makes_a_restore_point() {
        let runner = answering(tool_done(0, "Scanning"));
        let (outcome, ran_job) = with_job(runner, |ps| scan_hardware(ps));
        assert_eq!(outcome, ran(told("Hardware scan finished.", false, "Scanning"), false));
        assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", "scan"), ("Arg", "")], true));
    }

    /// `text` decoded from base64 as UTF-16LE (PowerShell's `-EncodedCommand`).
    #[cfg(windows)]
    fn decoded(text: &str) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut bits = Vec::new();
        for c in text.bytes().filter(|&c| c != b'=') {
            let v = ALPHABET.iter().position(|&a| a == c).expect("base64") as u32;
            bits.extend((0..6).rev().map(|i| (v >> i) & 1));
        }
        let bytes: Vec<u8> = bits.chunks_exact(8).map(|b| b.iter().fold(0u8, |acc, &bit| acc << 1 | bit as u8)).collect();
        let units: Vec<u16> = bytes.chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        String::from_utf16_lossy(&units)
    }

    // Windows only: the production elevated helper (see `test_powershell`).
    #[cfg(windows)]
    #[test]
    fn on_windows_a_scan_runs_the_system_powershell_elevated_with_the_encoded_bootstrap() {
        let runner = runner();
        runner.answer(crate::platform::elevation_cancelled());
        let outcome = super::test_powershell::production(|| scan_hardware(runner.as_ref()));
        assert_eq!(outcome, Outcome::Cancelled(CANCELLED_TEXT.into()), "a dismissed prompt cancels it");
        let launches = runner.launches();
        let [Launch::RunElevated { program, args }] = &launches[..] else { panic!("one elevated run expected, got {launches:?}") };
        assert!(program.to_lowercase().ends_with(r"\system32\windowspowershell\v1.0\powershell.exe") && program.contains(":\\"), "the system folder's PowerShell by its full path: {program}");
        assert_eq!(args[..7], ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-EncodedCommand"]);
        assert_eq!(args.len(), 8, "the script travels only inside the encoded bootstrap");
        let bootstrap = decoded(&args[7]);
        assert!(bootstrap.contains(";Mode='scan';Arg=''"), "the job's named arguments are in the bootstrap: {bootstrap}");
    }

    #[test]
    fn an_unload_stops_the_service_and_tells_each_sc_answer() {
        let runner = answering(tool_done(0, ""));
        let (outcome, ran_job) = with_job(runner, |ps| unload(ps, "acme"));
        assert_eq!(outcome, ran(told("The driver was asked to unload.", false, ""), false));
        assert_eq!(ran_job, job(TOOL_SCRIPT, &[("Mode", "stop"), ("Arg", "acme")], true));
        for (code, message, error) in [
            (1062, "The driver is not loaded.", false),
            (1052, "The driver refused to unload; it stays loaded until Windows restarts.", true),
            (1051, "Not unloaded: other drivers depend on it.", true),
            (87, "Finished with code 87. See the output below.", true),
        ] {
            let runner = answering(tool_done(code, ""));
            assert_eq!(unload(runner.as_ref(), "acme"), ran(told(message, error, ""), false), "{code}");
        }
    }

    // ------------------------------------------------- driver store jobs

    #[test]
    fn removing_packages_runs_the_store_script_elevated_and_reads_one_run_per_package() {
        let runner = answering(serde_json::json!({ "ok": true, "error": "", "items": [
            { "name": "oem1.inf", "code": 0, "output": "Deleted." },
            { "name": "oem2.inf", "code": 3010, "output": "Restart." }
        ] }));
        let (outcome, ran_job) = with_job(runner, |ps| remove_packages(ps, &["oem1.inf".into(), "oem2.inf".into()], false, false));
        assert_eq!(ran_job, job(STORE_SCRIPT, &[("Mode", "delete"), ("Names", "oem1.inf,oem2.inf"), ("Folder", ""), ("Force", "0")], true));
        let runs = vec![
            PackageRun { name: "oem1.inf".into(), result: Ok(()) },
            PackageRun { name: "oem2.inf".into(), result: Ok(()) },
        ];
        assert_eq!(outcome, ran(Ok(runs), true));
    }

    #[test]
    fn a_forced_removal_with_a_restore_point_and_an_unreadable_result() {
        let runner = answering(serde_json::json!({ "ok": false, "error": "Unknown mode", "ran": true, "steps": { "restore-point": { "state": "created" } } }));
        let (outcome, ran_job) = with_job(runner, |ps| remove_packages(ps, &["oem1.inf".into()], true, true));
        assert_eq!(ran_job, job(&with_restore_point(STORE_SCRIPT), &[("Mode", "delete"), ("Names", "oem1.inf"), ("Folder", ""), ("Force", "1"), ("Steps", "restore-point,delete")], true));
        assert_eq!(outcome, Outcome::Ran(Ran { restore_note: Some("Restore point created.".into()), restart: false, value: Err("Unknown mode".into()) }));
    }

    #[test]
    fn exporting_packages_copies_them_into_the_folder_elevated_without_a_restore_point() {
        let runner = answering(serde_json::json!({ "ok": true, "items": [{ "name": "oem1.inf", "code": 0, "output": "Exported." }] }));
        let (outcome, ran_job) = with_job(runner, |ps| export_packages(ps, &["oem1.inf".into()], r"D:\backup"));
        assert_eq!(ran_job, job(STORE_SCRIPT, &[("Mode", "export"), ("Names", "oem1.inf"), ("Folder", r"D:\backup"), ("Force", "0")], true));
        assert_eq!(outcome, ran(Ok(vec![PackageRun { name: "oem1.inf".into(), result: Ok(()) }]), false));
    }

    // ================================================= driver store (#213)

    fn store_item(name: &str, code: i64, output: &str) -> serde_json::Value {
        serde_json::json!({ "name": name, "code": code, "output": output })
    }

    #[test]
    fn the_store_script_forces_only_when_asked_and_calls_pnputil_by_its_system_path() {
        let plain = STORE_SCRIPT.find("/delete-driver $name 2>&1").expect("the plain removal");
        let forced = STORE_SCRIPT.find("/delete-driver $name /uninstall /force").expect("the forced removal");
        assert!(STORE_SCRIPT.find("$Force -eq '1'").unwrap() < forced && forced < plain, "force sits behind its own condition");
        assert_eq!(STORE_SCRIPT.matches("/force").count(), 1);
        assert!(STORE_SCRIPT.contains("[Environment]::SystemDirectory") && STORE_SCRIPT.contains("pnputil.exe"));
        assert!(STORE_SCRIPT.contains("/export-driver $name $Folder"));
        assert!(STORE_SCRIPT.contains("New-Item -ItemType Directory -Path $Folder -Force"), "the backup folder is created first");
    }

    #[test]
    fn a_failed_package_tells_pnputils_failed_line_else_its_last_line_else_its_code() {
        let runner = answering(serde_json::json!({ "ok": true, "items": [
            store_item("oem1.inf", 1, "Microsoft PnP Utility\n\nDeleting driver package: oem1.inf\nFailed to delete driver package: The package is in use.\n"),
            store_item("oem2.inf", 2, "Something went wrong.\nAccess is denied."),
            store_item("oem3.inf", 5, ""),
            store_item("oem4.inf", 0, "Driver package deleted successfully."),
        ] }));
        let outcome = remove_packages(runner.as_ref(), &["oem1.inf".into(), "oem2.inf".into(), "oem3.inf".into(), "oem4.inf".into()], false, false);
        let runs = vec![
            PackageRun { name: "oem1.inf".into(), result: Err("The package is in use".into()) },
            PackageRun { name: "oem2.inf".into(), result: Err("Access is denied".into()) },
            PackageRun { name: "oem3.inf".into(), result: Err("pnputil returned code 5".into()) },
            PackageRun { name: "oem4.inf".into(), result: Ok(()) },
        ];
        assert_eq!(outcome, ran(Ok(runs), false), "no package asked for a restart");
    }

    #[test]
    fn a_store_job_that_could_not_run_says_why() {
        let runner = answering(serde_json::json!({ "ok": false, "error": "Access to the path is denied." }));
        assert_eq!(export_packages(runner.as_ref(), &["oem1.inf".into()], r"D:\B"), ran(Err("Access to the path is denied.".into()), false));
        let runner = answering(serde_json::json!({ "ok": false, "error": "" }));
        assert_eq!(export_packages(runner.as_ref(), &["oem1.inf".into()], r"D:\B"), ran(Err("unknown error".into()), false));
    }

    #[test]
    fn a_dismissed_prompt_cancels_a_removal_and_a_backup() {
        for job in [0, 1] {
            let runner = runner();
            runner.answer(crate::platform::elevation_cancelled());
            let outcome = if job == 0 { remove_packages(runner.as_ref(), &["oem1.inf".into()], false, true) } else { export_packages(runner.as_ref(), &["oem1.inf".into()], r"D:\B") };
            assert_eq!(outcome, Outcome::Cancelled(CANCELLED_TEXT.into()), "job {job}");
        }
    }
}

// ===================================================================
// Tests of the tool script (#212), moved from the shared engine.
// ===================================================================

#[cfg(test)]
mod tool_script_tests {
    use super::*;
    use crate::addons::drivers::{DriversAdapter, SystemAdapter};
    use super::tests::{answering, job, with_job};
    use crate::platform::AddonContext;

    /// What the tool script's run in `mode` with this exit `code` is told as.
    fn told_for(mode: &str, code: i64, output: &str) -> Outcome<Told> {
        let runner = answering(serde_json::json!({ "ok": true, "error": "", "code": code, "output": output }));
        match mode {
            "inf" => install_package(runner.as_ref(), "x.inf", false),
            "scan" => scan_hardware(runner.as_ref()),
            "stop" => unload(runner.as_ref(), "acme"),
            "disable-device" => device_action(runner.as_ref(), DeviceAction::Disable, "X", false),
            "enable-device" => device_action(runner.as_ref(), DeviceAction::Enable, "X", false),
            "restart-device" => device_action(runner.as_ref(), DeviceAction::Restart, "X", false),
            "rollback-device" => device_action(runner.as_ref(), DeviceAction::Rollback, "X", false),
            other => panic!("no mode {other}"),
        }
    }

    fn message(outcome: Outcome<Told>) -> (String, bool) {
        match outcome {
            Outcome::Ran(ran) => (ran.value.message, ran.value.error),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_tool_script_calls_system_tools_by_their_system32_path() {
        for line in TOOL_SCRIPT.lines() {
            assert!(!line.contains("& pnputil") && !line.contains("& sc.exe"), "found a PATH lookup: {line}");
        }
        assert!(TOOL_SCRIPT.contains("[Environment]::SystemDirectory"));
    }

    #[test]
    fn the_tool_script_runs_each_device_action_through_pnputil_by_its_system_path() {
        for (mode, switch) in [("disable-device", "/disable-device"), ("enable-device", "/enable-device"), ("restart-device", "/restart-device")] {
            let line = TOOL_SCRIPT.lines().find(|l| l.contains(&format!("'{mode}'"))).unwrap_or_else(|| panic!("no {mode} arm"));
            assert!(line.contains(&format!("& $pnputil {switch} $Arg")), "{line}");
        }
    }

    #[test]
    fn the_rollback_arm_calls_device_managers_api_from_memory_by_system_paths() {
        let arm = TOOL_SCRIPT.split("'rollback-device' {").nth(1).and_then(|r| r.split("'stop' {").next()).expect("a rollback arm");
        for needed in ["DiRollbackDriver", "newdev.dll", "setupapi.dll", "SetupDiOpenDeviceInfoW", "SetupDiDestroyDeviceInfoList", "AssemblyBuilderAccess]::Run", "[Environment]::SystemDirectory"] {
            assert!(arm.contains(needed), "missing {needed}");
        }
        // ROLLBACK_FLAG_NO_UI (0x1 in newdev.h) is the flags argument.
        assert!(arm.contains("[IntPtr]::Zero, 1, [ref]$reboot"), "{arm}");
        // Nothing is compiled to disk, nothing is written, no other tool runs.
        for forbidden in ["Add-Type", "csc", "Out-File", "Set-Content", "& $pnputil", "RunAndSave", "AssemblyBuilderAccess]::Save"] {
            assert!(!arm.contains(forbidden), "{forbidden} must not be in the rollback arm");
        }
    }

    #[test]
    fn a_device_action_with_a_restore_point_names_its_mode_after_the_restore_point_step() {
        for (action, mode) in [(DeviceAction::Disable, "disable-device"), (DeviceAction::Enable, "enable-device"), (DeviceAction::Restart, "restart-device"), (DeviceAction::Rollback, "rollback-device")] {
            let runner = answering(serde_json::json!({ "ok": true, "code": 0, "output": "", "steps": { "restore-point": { "state": "created" } } }));
            let (_, ran_job) = with_job(runner, move |ps| device_action(ps, action, "X", true));
            let steps = format!("restore-point,{mode}");
            assert_eq!(ran_job, job(&with_restore_point(TOOL_SCRIPT), &[("Mode", mode), ("Arg", "X"), ("Steps", steps.as_str())], true), "{action:?}");
        }
    }

    #[test]
    fn pnputil_codes_for_a_driver_package() {
        assert_eq!(message(told_for("inf", 0, "")), ("Driver package installed.".to_string(), false));
        assert_eq!(message(told_for("inf", 2, "")), ("Finished with code 2. See the output below.".to_string(), true));
    }

    #[test]
    fn pnputil_codes_for_a_hardware_scan() {
        assert!(matches!(told_for("scan", 3010, ""), Outcome::Ran(Ran { restart: true, .. })));
        assert_eq!(message(told_for("scan", 5, "")), ("Finished with code 5. See the output below.".to_string(), true));
    }

    #[test]
    fn every_device_action_reads_its_codes_alike_and_only_a_rollback_reads_259_as_no_previous_driver() {
        for mode in ["disable-device", "enable-device", "restart-device", "rollback-device"] {
            assert_eq!(message(told_for(mode, 0, "ok")), ("Done.".to_string(), false), "{mode}");
            assert_eq!(message(told_for(mode, 3010, "ok")), ("Restart Windows to finish.".to_string(), false), "{mode}");
            assert_eq!(message(told_for(mode, 1, "Failed.\nThe device is in use.")), ("Windows refused: The device is in use.".to_string(), true), "{mode}");
        }
        assert_eq!(message(told_for("rollback-device", 259, "No more data is available.")), ("No previous driver is kept for this device.".to_string(), true));
        assert_eq!(message(told_for("disable-device", 259, "No.")), ("Windows refused: No.".to_string(), true));
    }

    /// Reads this PC's drivers: `cargo test -- --ignored --nocapture`.
    /// Runs the rollback arm in real Windows PowerShell, without elevation and
    /// without ever calling `DiRollbackDriver`: it builds the dynamic assembly
    /// and opens a present device through SetupAPI. Catches the arm's own bugs
    /// (argument types, struct size) that the launch tests cannot.
    #[test]
    #[ignore]
    fn the_rollback_arm_builds_its_assembly_and_opens_a_present_device_on_this_pc() {
        let device = SystemAdapter::from_context(&AddonContext::system(crate::availability::Availability::this_system())).devices().expect("devices listed").into_iter().find(|d| d.present && !d.instance_id.is_empty()).expect("a present device");
        let arm = TOOL_SCRIPT.split("'rollback-device' {").nth(1).and_then(|r| r.split("'stop' {").next()).expect("a rollback arm");
        let call = "elseif (-not $n::DiRollbackDriver($set, $data, [IntPtr]::Zero, 1, [ref]$reboot))";
        assert!(arm.contains(call), "the rollback call changed: update this test");
        // The very same arm, with the rollback call itself taken out.
        let arm = arm.replace(call, "elseif ($false)");
        let script = format!(
            "$ErrorActionPreference='Stop'\n$Arg={}\nswitch ('rollback-device') {{\n'rollback-device' {{{arm}}}\nWrite-Output \"rc=$rc\"\nWrite-Output \"out=$o\"\n",
            format!("'{}'", device.instance_id.replace('\'', "''"))
        );
        let file = std::env::temp_dir().join(format!("upcm-rollback-arm-{}.ps1", std::process::id()));
        std::fs::write(&file, format!("\u{feff}{script}")).expect("script written");
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let out = std::process::Command::new(format!(r"{system}\System32\WindowsPowerShell\v1.0\powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&file)
            .output()
            .expect("powershell ran");
        let _ = std::fs::remove_file(&file);
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        println!("{text}");
        assert!(text.lines().any(|l| l.trim() == "rc=0"), "the arm did not open {}: {text}", device.instance_id);
    }
}
