//! macOS: no uninstall registry yet.

/// The uninstall registry is not available on this system yet. `Uninstaller::uninstall`
/// reports that before it gets here, so "still listed" is never asked.
pub fn still_listed(_: &str) -> bool {
    true
}

/// The uninstall registry is not available on this system yet: no entry is there.
pub fn entry(_: &str) -> Option<(String, bool)> {
    None
}

/// There are no Store packages on this system.
pub fn remove_package(_: &crate::platform::AddonContext, _: &str) -> Result<serde_json::Value, String> {
    Err(crate::availability::not_read_on_this_system())
}

/// Splits the arguments of a command line at whitespace: no uninstall
/// registry here, and Windows' quoting rules do not apply.
/// Only for uninstall entries, which this system does not have yet.
pub fn split_arguments(params: &str) -> Vec<String> {
    params.split_whitespace().map(str::to_string).collect()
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
