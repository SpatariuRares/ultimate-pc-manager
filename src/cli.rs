//! The command line: what the app was started to do, read before any
//! window is created, and the `--help` text that documents it.

/// What the app was started to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    /// Print [`HELP`] and exit.
    Help,
    /// No window: the stdio bridge to the running app's MCP endpoint.
    Mcp,
    /// The desktop app (its own flags are read later, by the app).
    App,
}

/// The mode the arguments ask for (the first is the program's path).
/// `--help` wins over `--mcp`.
pub fn mode(args: &[String]) -> Mode {
    let flags = args.get(1..).unwrap_or_default();
    if flags.iter().any(|a| a == "--help" || a == "-h") {
        Mode::Help
    } else if flags.iter().any(|a| a == "--mcp") {
        Mode::Mcp
    } else {
        Mode::App
    }
}

/// The value of `--startup-tab <tab>` (or `--startup-tab=<tab>`), if given.
pub fn startup_tab(args: &[String]) -> Option<&str> {
    let flags = args.get(1..).unwrap_or_default();
    flags.iter().enumerate().find_map(|(i, a)| match a.strip_prefix("--startup-tab") {
        Some("") => flags.get(i + 1).map(String::as_str),
        Some(rest) => rest.strip_prefix('='),
        None => None,
    })
}

/// The `--help` text.
pub const HELP: &str = "\
Ultimate PC Manager: processes, performance, services and startup apps.

Usage: ultimate-pc-manager [options]

Options:
  --page \"<name>\"            Open the given page (a side menu name, Settings or Colors).
  --drivers-scope <scope>    Open Drivers on Kernel modules with that scope
                             (all, loaded, not-loaded, third-party, file-system).
  --startup-tab <tab>        Show Startup apps on that tab (apps, scheduled).
  --screenshot <file.png>    Save an image of the window after two samples, then close.
  --theme dark|light         Use that theme for this run only.
  --mcp                      Open no window: connect an AI client to the running app
                             over MCP (Model Context Protocol) on standard input and
                             output. The app must be open with Settings > General >
                             AI clients > \"Answer AI clients (MCP)\" on; otherwise the
                             client gets a JSON-RPC error. Read-only: nothing on the
                             PC can be changed through it, and nothing leaves the PC.
  -h, --help                 Print this help and exit.
";

#[cfg(test)]
mod tests {
    use super::*;

    fn args(flags: &[&str]) -> Vec<String> {
        std::iter::once("app").chain(flags.iter().copied()).map(String::from).collect()
    }

    #[test]
    fn mcp_is_read_from_the_command_line_and_help_wins() {
        assert_eq!(mode(&args(&["--mcp"])), Mode::Mcp);
        assert_eq!(mode(&args(&["--help"])), Mode::Help);
        assert_eq!(mode(&args(&["-h"])), Mode::Help);
        assert_eq!(mode(&args(&["--mcp", "--help"])), Mode::Help);
    }

    #[test]
    fn without_mcp_or_help_the_app_opens_as_before() {
        assert_eq!(mode(&args(&[])), Mode::App);
        assert_eq!(mode(&args(&["--page", "Settings", "--theme", "dark"])), Mode::App);
        assert_eq!(mode(&[]), Mode::App);
    }

    #[test]
    fn the_startup_tab_is_read_in_both_forms() {
        assert_eq!(startup_tab(&args(&["--page", "startup", "--startup-tab", "scheduled"])), Some("scheduled"));
        assert_eq!(startup_tab(&args(&["--startup-tab=apps"])), Some("apps"));
        assert_eq!(startup_tab(&args(&["--startup-tab"])), None, "no value");
        assert_eq!(startup_tab(&args(&["--page", "startup"])), None);
    }

    #[test]
    fn the_help_documents_mcp_and_the_existing_flags() {
        for flag in ["--mcp", "--page", "--drivers-scope", "--startup-tab", "--screenshot", "--theme", "--help"] {
            assert!(HELP.contains(flag), "{flag} in the help");
        }
        assert!(HELP.contains("Answer AI clients (MCP)"), "the help names the switch");
    }
}
