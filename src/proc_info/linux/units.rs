//! Linux: the service manager's units in a cgroup path, and the desktop id
//! of the app whose unit holds a process.

/// A desktop application's unit of the service manager (`app-gnome-x-12.scope`).
pub(super) fn is_app_unit(component: &str) -> bool {
    component.starts_with("app-") && (component.ends_with(".scope") || component.ends_with(".service"))
}

/// The desktop id of the app whose unit holds the process, from its cgroup
/// path. The service manager names an app's unit
/// `app[-<launcher>]-<id>-<random>.scope` or `app[-<launcher>]-<id>[@<random>].service`,
/// with each dash inside the launcher or the id escaped as `\x2d`: the id is
/// the last part between unescaped dashes, and names the app's `.desktop` file.
pub fn app_id_of(cgroup: &str) -> Option<String> {
    let unit = cgroup.rsplit('/').find(|c| is_app_unit(c))?;
    let body = unit.strip_prefix("app-")?;
    let name = match body.strip_suffix(".scope") {
        Some(scope) => scope.rsplit_once('-').map_or(scope, |(name, _random)| name),
        None => body.strip_suffix(".service")?.split('@').next()?,
    };
    let id = unescape_unit(name.rsplit('-').next()?);
    // An AppImage's unit names its file's path, not a desktop id.
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

/// A unit name's `\xNN` escapes written back as their characters.
fn unescape_unit(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(at) = rest.find("\\x") {
        out.push_str(&rest[..at]);
        let hex = rest.get(at + 2..at + 4).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(char::from(byte));
                rest = &rest[at + 4..];
            }
            None => {
                out.push_str("\\x");
                rest = &rest[at + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}
