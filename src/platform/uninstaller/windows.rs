//! Windows: the uninstall registry.

use winreg::enums::*;
use winreg::RegKey;

const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

/// Whether the uninstall registry still has the entry `key`
/// ("HKLM\{id}", "HKLM32\{id}" or "HKCU\{id}").
pub fn still_listed(key: &str) -> bool {
    open(key).is_some()
}

/// The entry `key`'s UninstallString and whether it is a Windows
/// Installer product (WindowsInstaller = 1).
pub fn entry(key: &str) -> Option<(String, bool)> {
    let k = open(key)?;
    let command = k.get_value::<String, _>("UninstallString").unwrap_or_default().trim().to_string();
    Some((command, k.get_value::<u32, _>("WindowsInstaller").unwrap_or(0) == 1))
}

/// Opens the entry `key`, if it is there.
fn open(key: &str) -> Option<RegKey> {
    let (hive, sub) = key.split_once('\\')?;
    let (root, path) = match hive {
        "HKLM" => (RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL),
        "HKLM32" => (RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL32),
        "HKCU" => (RegKey::predef(HKEY_CURRENT_USER), UNINSTALL),
        _ => return None,
    };
    root.open_subkey(format!(r"{path}\{sub}")).ok()
}

/// Removes the Store package `package` for this account with the
/// PowerShell helper: its JSON result (`ok`, `error`).
pub fn remove_package(ctx: &crate::platform::AddonContext, package: &str) -> Result<serde_json::Value, String> {
    crate::platform::powershell::run_script(&*ctx.runner(), REMOVE_SCRIPT, &[("Package", package)])
}

/// Removes a Store package for this account.
const REMOVE_SCRIPT: &str = r#"param([string]$Out, [string]$Package)
$res = [ordered]@{ ok = $false; error = '' }
try {
  Remove-AppxPackage -Package $Package -ErrorAction Stop
  $res.ok = $true
} catch { $res.error = $_.Exception.Message }
ConvertTo-Json -InputObject $res | Out-File -FilePath $Out -Encoding utf8
"#;

/// Splits the arguments of a registered command line (what follows its
/// program) into its tokens as a Windows program reads them, each one kept
/// exactly as written (quotes and backslashes included), so the parameters
/// the Windows runner builds from them are the registered text byte for
/// byte (the uninstaller hands them over as a registered command line, see
/// `registered_params` in the Windows platform module).
///
/// Tokens end at a space or tab outside double quotes, with the C runtime's
/// quoting: a double quote starts or ends a quoted part (`""` inside one is
/// a quote), and an odd run of backslashes makes the quote after it
/// literal. One space between two tokens is implied; any other run of
/// spaces and tabs stays in front of the token that follows it.
pub fn split_arguments(params: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut gap = String::new();
    let mut in_token = false;
    let mut quoted = false;
    let mut chars = params.chars().peekable();
    while let Some(c) = chars.next() {
        if matches!(c, ' ' | '\t') && !quoted {
            if in_token {
                tokens.push(std::mem::take(&mut token));
                in_token = false;
            }
            gap.push(c);
            continue;
        }
        if !in_token {
            in_token = true;
            if tokens.is_empty() || gap != " " {
                token.push_str(&gap);
            }
            gap.clear();
        }
        token.push(c);
        match c {
            '\\' => {
                let mut n = 1;
                while let Some(b) = chars.next_if_eq(&'\\') {
                    token.push(b);
                    n += 1;
                }
                if let Some(q) = chars.next_if_eq(&'"') {
                    token.push(q);
                    if n % 2 == 0 {
                        toggle(&mut quoted, &mut token, &mut chars);
                    }
                }
            }
            '"' => toggle(&mut quoted, &mut token, &mut chars),
            _ => {}
        }
    }
    if in_token {
        tokens.push(token);
    }
    tokens
}

/// A quoting double quote: inside a quoted part a second one right after it
/// is a literal quote (kept in `token`); otherwise it starts or ends the part.
fn toggle(quoted: &mut bool, token: &mut String, chars: &mut std::iter::Peekable<std::str::Chars>) {
    if *quoted {
        if let Some(q) = chars.next_if_eq(&'"') {
            token.push(q);
            return;
        }
    }
    *quoted = !*quoted;
}

#[cfg(test)]
mod tests {
    use super::split_arguments;

    /// The ShellExecute parameters the Windows runner builds for `params`
    /// split into tokens.
    fn rebuilt(params: &str) -> String {
        let tokens = split_arguments(params);
        let tokens: Vec<&str> = tokens.iter().map(String::as_str).collect();
        crate::platform::windows::registered_params(&tokens)
    }

    #[test]
    fn a_backslash_escaped_quote_reaches_shell_execute_byte_for_byte() {
        for params in [r#"a\"b"#, r#"/S a\"b /q"#] {
            assert_eq!(rebuilt(params), params, "{params:?}");
        }
    }

    #[test]
    fn each_token_is_kept_exactly_as_written() {
        assert_eq!(split_arguments(r#"/S /D="C:\Program Files\Tool" "a \"q\"" """#), ["/S", r#"/D="C:\Program Files\Tool""#, r#""a \"q\"""#, r#""""#]);
        assert_eq!(split_arguments(r#""C:\x y\a.dll",Entry /q"#), [r#""C:\x y\a.dll",Entry"#, "/q"]);
        assert_eq!(split_arguments("/S  /D=x\t/q"), ["/S", "  /D=x", "\t/q"], "a gap other than one space stays with the next token");
        assert!(split_arguments("").is_empty());
    }

    #[test]
    fn an_nsis_install_folder_reaches_shell_execute_byte_for_byte() {
        let params = r#"/S /D="C:\Program Files\Tool""#;
        assert_eq!(rebuilt(params), params);
        let raw = r"/S /D=C:\Program Files\Tool";
        assert_eq!(rebuilt(raw), raw, "NSIS reads a raw /D= to the end of the line");
    }

    #[test]
    fn a_rundll32_entry_reaches_shell_execute_byte_for_byte() {
        let params = r#""C:\Program Files\Tool\setup.dll",Uninstall /quiet"#;
        assert_eq!(rebuilt(params), params);
        let plain = r"C:\PROGRA~1\Tool\x.dll,Remove";
        assert_eq!(rebuilt(plain), plain);
    }

    #[test]
    fn runs_of_spaces_and_tabs_reach_shell_execute_byte_for_byte() {
        for params in ["/S  /norestart", "-uninstall   \"a  b\"\t-x", r#"a \\"b c\\" """#, r#""unclosed  quote"#] {
            assert_eq!(rebuilt(params), params, "{params:?}");
        }
    }
}

/// No program is run as root from the folders only root writes here.
pub(crate) fn root_program_of(_: &crate::platform::AddonContext, _: &str) -> Option<String> {
    None
}

/// No program is run as root from the folders only root writes here.
pub(crate) fn system_root_program(_: &str) -> Option<String> {
    None
}

/// No program runs as root through pkexec here (only Linux has it).
pub(crate) fn root_command(_: &crate::platform::AddonContext, _: &str, _: &dyn Fn(&str) -> Option<String>) -> Result<Vec<String>, super::NotRunnable> {
    Err(super::NotRunnable::NoPkexec)
}

/// There are no packages of the system's own sources here (only Linux has them).
pub fn run_package(_: &crate::platform::AddonContext, _: super::PackageWork, _: super::PackageSource, _: &[String], _: &super::Installation, _: &str, _: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    Err(crate::availability::not_read_on_this_system())
}
