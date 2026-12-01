//! macOS: the proxy of the system configuration (Network settings), read
//! with `scutil --proxy` when no `HTTPS_PROXY`-style variable is set.

use super::{proxy_for, HOST};
use crate::platform::{ProcessRunner, Ran};

/// The proxy of the `HTTPS_PROXY`-style environment variables.
pub fn env_proxy() -> Option<ureq::Proxy> {
    ureq::Proxy::try_from_env()
}

/// The system proxy for [`HOST`], from the system configuration proxies.
pub fn system_proxy() -> Option<String> {
    system_proxy_through(&crate::platform::SystemRunner)
}

/// The system proxy for [`HOST`], from the output of `scutil --proxy` run
/// through `runner` (proxy auto-config scripts are not read).
pub fn system_proxy_through(runner: &dyn ProcessRunner) -> Option<String> {
    let output = scutil_proxy(runner)?;
    let settings = parse_scutil(&output);
    let address = |scheme: &str| {
        let enabled = settings.value(&format!("{scheme}Enable")) == Some("1");
        let host = settings.value(&format!("{scheme}Proxy")).filter(|h| !h.is_empty())?;
        enabled.then(|| match settings.value(&format!("{scheme}Port")) {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        })
    };
    let server = [("https", address("HTTPS")), ("http", address("HTTP"))]
        .into_iter()
        .filter_map(|(scheme, a)| a.map(|a| format!("{scheme}={a}")))
        .collect::<Vec<_>>()
        .join(";");
    let mut bypass = settings.exceptions.clone();
    if settings.value("ExcludeSimpleHostnames") == Some("1") {
        bypass.push("<local>".into());
    }
    proxy_for(&server, &bypass.join(";"), HOST)
}

/// The output of `scutil --proxy`; none when it could not run or failed.
fn scutil_proxy(runner: &dyn ProcessRunner) -> Option<String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("upcm-proxy-{}-{n}.txt", std::process::id()));
    let ran = runner.run("scutil", &["--proxy"], &file, &AtomicBool::new(false), &mut |_| {});
    let text = std::fs::read_to_string(&file).ok();
    let _ = std::fs::remove_file(&file);
    match ran {
        Ran::Exited(0) => text,
        _ => None,
    }
}

/// The settings of a `scutil --proxy` dictionary.
struct Settings {
    values: Vec<(String, String)>,
    exceptions: Vec<String>,
}

impl Settings {
    fn value(&self, key: &str) -> Option<&str> {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// Reads the top-level "Key : value" lines and the `ExceptionsList` array.
fn parse_scutil(text: &str) -> Settings {
    let mut settings = Settings { values: Vec::new(), exceptions: Vec::new() };
    let mut array: Option<String> = None;
    for line in text.lines().map(str::trim) {
        if line == "}" {
            array = None;
            continue;
        }
        let Some((key, value)) = line.split_once(" : ") else { continue };
        let (key, value) = (key.trim(), value.trim());
        match &array {
            Some(name) if name == "ExceptionsList" => settings.exceptions.push(value.to_string()),
            Some(_) => {}
            None if value.starts_with("<array>") || value.starts_with("<dictionary>") => array = Some(key.to_string()),
            None => settings.values.push((key.to_string(), value.to_string())),
        }
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{Launch, RecordingRunner, When};

    const BOTH: &str = "<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
    1 : 169.254/16
  }
  FTPPassive : 1
  HTTPEnable : 1
  HTTPPort : 8080
  HTTPProxy : plain.corp
  HTTPSEnable : 1
  HTTPSPort : 8443
  HTTPSProxy : secure.corp
}
";

    fn proxy(code: i32, output: &str) -> (Option<String>, Vec<Launch>) {
        let runner = RecordingRunner::default();
        runner.prepare(When::Nth(0), code, output);
        let found = system_proxy_through(&runner);
        (found, runner.launches())
    }

    #[test]
    fn the_proxy_comes_from_scutil_and_https_wins() {
        let (found, launches) = proxy(0, BOTH);
        assert_eq!(found.as_deref(), Some("http://secure.corp:8443"));
        assert!(matches!(&launches[..], [Launch::Run { program, args, .. }] if program == "scutil" && args == &["--proxy"]), "{launches:?}");
    }

    #[test]
    fn the_http_proxy_is_used_when_https_is_off() {
        let off = BOTH.replace("HTTPSEnable : 1", "HTTPSEnable : 0");
        assert_eq!(proxy(0, &off).0.as_deref(), Some("http://plain.corp:8080"));
    }

    #[test]
    fn no_enabled_proxy_means_no_proxy() {
        assert_eq!(proxy(0, "<dictionary> {\n}\n").0, None);
        let off = BOTH.replace("HTTPSEnable : 1", "HTTPSEnable : 0").replace("HTTPEnable : 1", "HTTPEnable : 0");
        assert_eq!(proxy(0, &off).0, None);
    }

    #[test]
    fn a_failed_scutil_means_no_proxy() {
        assert_eq!(proxy(1, BOTH).0, None);
        assert_eq!(system_proxy_through(&RecordingRunner::default()), None, "not started");
    }

    #[test]
    fn the_exceptions_list_bypasses_the_proxy_for_the_test_host() {
        let with = |exception: &str| BOTH.replace("1 : 169.254/16", &format!("1 : {exception}"));
        assert_eq!(proxy(0, &with("*.cloudflare.com")).0, None);
        assert_eq!(proxy(0, &with("speed.cloudflare.com")).0, None);
        assert_eq!(proxy(0, &with("example.com")).0.as_deref(), Some("http://secure.corp:8443"));
    }

    #[test]
    fn excluded_simple_hostnames_do_not_bypass_the_dotted_test_host() {
        let simple = BOTH.replace("FTPPassive : 1", "ExcludeSimpleHostnames : 1");
        assert_eq!(proxy(0, &simple).0.as_deref(), Some("http://secure.corp:8443"));
    }
}
