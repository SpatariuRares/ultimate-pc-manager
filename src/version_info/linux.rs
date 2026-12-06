//! Linux: a program has no version details, but the desktop entry that
//! launches it (`.desktop` file) describes it: that text is its description.
//!
//! The entry whose `Exec` (or `TryExec`) names the program is the one: by the
//! full path when it gives one, else by the program's file name. A full-path
//! match wins over a name match.

use crate::fs_root::FsRoot;
use crate::availability::SystemFacility;

/// The system facilities this reader implements here: the description from the
/// program's desktop entry.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::FileVersionInfo];

/// The description of the program at `path` from the desktop entries of
/// this system.
pub fn description(path: &str) -> Option<String> {
    let dirs = application_dirs(&|name| std::env::var(name).ok());
    description_in(&FsRoot::system(), &dirs, path)
}

/// The folders (relative to the root) the desktop entries are read from: the
/// user's data folder, the system's data folders and Flatpak's exports.
pub fn application_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    data_dirs(env).into_iter().map(|base| format!("{base}/applications")).collect()
}

/// The data folders, most important first: the user's, the system's and
/// Flatpak's exports. Desktop entries live in their `applications`, icon
/// themes in their `icons`.
pub fn data_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let system = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let flatpak = ["/var/lib/flatpak/exports/share".to_string()];
    let mut dirs: Vec<String> = Vec::new();
    for base in data_home(env).into_iter().chain(system.split(':').map(String::from)).chain(flatpak) {
        let base = base.trim_end_matches('/').to_string();
        if !base.is_empty() && !dirs.contains(&base) {
            dirs.push(base);
        }
    }
    dirs
}

/// The locales a localized key (`Name[it]`) is looked up by, best first,
/// for the user's messages locale (`LC_ALL`, else `LC_MESSAGES`, else
/// `LANG`), as the desktop specification orders them: lang_COUNTRY@MODIFIER,
/// lang_COUNTRY, lang@MODIFIER, lang. None for the C locale.
pub(crate) fn name_locales(env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let Some(value) = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(|name| env(name).filter(|v| !v.is_empty())) else { return Vec::new() };
    // lang_COUNTRY.ENCODING@MODIFIER: the encoding plays no part.
    let (rest, modifier) = value.split_once('@').map_or((value.as_str(), None), |(r, m)| (r, Some(m)));
    let rest = rest.split('.').next().unwrap_or_default();
    let (lang, country) = rest.split_once('_').map_or((rest, None), |(l, c)| (l, Some(c)));
    if lang.is_empty() || lang == "C" || lang == "POSIX" {
        return Vec::new();
    }
    let mut locales = Vec::new();
    if let (Some(country), Some(modifier)) = (country, modifier) {
        locales.push(format!("{lang}_{country}@{modifier}"));
    }
    if let Some(country) = country {
        locales.push(format!("{lang}_{country}"));
    }
    if let Some(modifier) = modifier {
        locales.push(format!("{lang}@{modifier}"));
    }
    locales.push(lang.to_string());
    locales
}

/// The user's own data folder: `XDG_DATA_HOME`, else `~/.local/share`.
fn data_home(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let set = |name: &str| env(name).filter(|v| !v.is_empty());
    let home = set("XDG_DATA_HOME").or_else(|| set("HOME").map(|h| format!("{}/.local/share", h.trim_end_matches('/'))))?;
    Some(home.trim_end_matches('/').to_string()).filter(|h| !h.is_empty())
}

/// The user's own applications folder, the first of [`application_dirs`]:
/// where menu editors write their copies of the system's entries.
pub(crate) fn user_application_dir(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    data_home(env).map(|home| format!("{home}/applications"))
}

/// [`description`] over the folders `dirs` of `root`.
pub fn description_in(root: &FsRoot, dirs: &[String], path: &str) -> Option<String> {
    entry_value_in(root, dirs, path, DesktopEntry::description)
}

/// The icon (a theme's icon name, or a file) named by the desktop entry
/// of the program at `path`, found as [`description_in`] finds its entry.
pub fn icon_in(root: &FsRoot, dirs: &[String], path: &str) -> Option<String> {
    entry_value_in(root, dirs, path, DesktopEntry::icon)
}

/// The icon named by the desktop entry `<id>.desktop` of an app's id.
pub fn icon_of_app_in(root: &FsRoot, dirs: &[String], id: &str) -> Option<String> {
    dirs.iter().find_map(|dir| DesktopEntry::parse(&root.read(&format!("{dir}/{id}.desktop"))?).icon())
}

/// `value` of the desktop entry that launches the program at `path`: the
/// entry naming its full path, else the first naming its file name.
fn entry_value_in(root: &FsRoot, dirs: &[String], path: &str, value: fn(&DesktopEntry) -> Option<String>) -> Option<String> {
    let file_name = path.rsplit('/').next().filter(|n| !n.is_empty())?;
    let mut by_name = None;
    for entry in desktop_entries_in(root, dirs) {
        let Some(text) = value(&entry) else { continue };
        let programs = entry.programs();
        if programs.iter().any(|p| p == path) {
            return Some(text);
        }
        if by_name.is_none() && programs.iter().any(|p| !p.contains('/') && p == file_name) {
            by_name = Some(text);
        }
    }
    by_name
}

/// The desktop entries (`.desktop` files) of the folders `dirs` of `root`,
/// their subfolders' too, in folder order, each folder's by file name; read
/// one at a time.
pub(crate) fn desktop_entries_in<'a>(root: &'a FsRoot, dirs: &'a [String]) -> impl Iterator<Item = DesktopEntry> + 'a {
    dirs.iter().flat_map(move |dir| {
        let dir = dir.trim_start_matches('/');
        entry_files(root, dir).into_iter().filter_map(move |file| {
            let path = format!("{dir}/{file}");
            let text = root.read(&path)?;
            // The desktop specification's id: the file under its folder,
            // subfolders joined by '-' ("wine/Programs/x.desktop" is "wine-Programs-x.desktop").
            Some(DesktopEntry { id: file.replace('/', "-"), path, ..DesktopEntry::parse(&text) })
        })
    })
}

/// The desktop file ids of the entries of the folders `dirs` of `root`,
/// from their file names alone (no file is read).
pub(crate) fn desktop_file_ids_in<'a>(root: &'a FsRoot, dirs: &'a [String]) -> impl Iterator<Item = String> + 'a {
    dirs.iter().flat_map(move |dir| entry_files(root, dir.trim_start_matches('/'))).map(|file| file.replace('/', "-"))
}

/// The `.desktop` files under the folder `dir` of `root`, relative to it,
/// by name, each subfolder's in its place. A link to a folder is not
/// followed: it could lead back up.
fn entry_files(root: &FsRoot, dir: &str) -> Vec<String> {
    let mut files = Vec::new();
    for name in root.list_dir(dir) {
        let path = format!("{dir}/{name}");
        if std::fs::symlink_metadata(root.path(&path)).is_ok_and(|m| m.is_dir()) {
            files.extend(entry_files(root, &path).into_iter().map(|f| format!("{name}/{f}")));
        } else if name.ends_with(".desktop") {
            files.push(name);
        }
    }
    files
}

/// The keys of a desktop entry's `[Desktop Entry]` group the app reads.
#[derive(Default)]
pub(crate) struct DesktopEntry {
    /// Its file, relative to the root ("usr/share/applications/gimp.desktop").
    pub(crate) path: String,
    /// Its desktop file id: its file under its applications folder, a
    /// subfolder's with '-' for '/' ("wine-Programs-notepad.desktop").
    pub(crate) id: String,
    exec: String,
    try_exec: String,
    comment: String,
    generic_name: String,
    /// The name the application menu shows.
    pub(crate) name: String,
    /// Its icon: a theme icon name or a file path.
    pub(crate) icon: String,
    no_display: bool,
    hidden: bool,
    /// The localized names (`Name[it]`), by locale.
    names: Vec<(String, String)>,
}

impl DesktopEntry {
    fn parse(text: &str) -> Self {
        let mut entry = DesktopEntry::default();
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == "[Desktop Entry]";
            } else if inside {
                let Some((key, value)) = line.split_once('=') else { continue };
                let value = value.trim();
                if let Some(locale) = key.trim().strip_prefix("Name[").and_then(|k| k.strip_suffix(']')) {
                    entry.names.push((locale.to_string(), value.to_string()));
                    continue;
                }
                let field = match key.trim() {
                    "Exec" => &mut entry.exec,
                    "TryExec" => &mut entry.try_exec,
                    "Comment" => &mut entry.comment,
                    "GenericName" => &mut entry.generic_name,
                    "Name" => &mut entry.name,
                    "Icon" => &mut entry.icon,
                    "NoDisplay" => {
                        entry.no_display = value == "true";
                        continue;
                    }
                    "Hidden" => {
                        entry.hidden = value == "true";
                        continue;
                    }
                    _ => continue,
                };
                *field = value.to_string();
            }
        }
        entry
    }

    /// The entry with the name of the first of `locales` ([`name_locales`])
    /// it has a localized name for; its plain name without one.
    pub(crate) fn localized(mut self, locales: &[String]) -> Self {
        let localized = locales.iter().find_map(|l| self.names.iter().find(|(k, v)| k == l && !v.is_empty()));
        if let Some((_, name)) = localized {
            self.name = name.clone();
        }
        self
    }

    /// The entry as the user's copy `user` of it (with its id, in an
    /// earlier folder) overrides it: the copy's name, when it has one, and
    /// the copy's visibility.
    pub(crate) fn overridden_by(mut self, user: &DesktopEntry) -> Self {
        if !user.name.is_empty() {
            self.name = user.name.clone();
        }
        self.no_display = user.no_display;
        self.hidden = user.hidden;
        self
    }

    /// Shown in the application menu: not `NoDisplay=true`, not `Hidden=true`.
    pub(crate) fn visible(&self) -> bool {
        !self.no_display && !self.hidden
    }

    /// What the entry says the program is: its comment, else its generic
    /// name, else its name.
    pub(crate) fn description(&self) -> Option<String> {
        [&self.comment, &self.generic_name, &self.name].into_iter().find(|t| !t.is_empty()).cloned()
    }

    /// The icon the entry names, if any.
    fn icon(&self) -> Option<String> {
        (!self.icon.is_empty()).then(|| self.icon.clone())
    }

    /// The programs the entry launches, leaving out the generic launchers:
    /// an entry that starts `flatpak` or `python3` describes what it was
    /// given to run, not every process of that program.
    pub(crate) fn programs(&self) -> Vec<String> {
        [exec_program(&self.exec), exec_program(&self.try_exec)].into_iter().flatten().filter(|p| !is_generic_launcher(p)).collect()
    }
}

/// The program an `Exec` line starts: its first word (quotes honoured),
/// after an `env` prefix and its `NAME=value` words.
fn exec_program(exec: &str) -> Option<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in exec.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    let mut words = words.into_iter().peekable();
    if words.peek().is_some_and(|w| w == "env") {
        words.next();
    }
    words.find(|w| !w.is_empty() && !is_assignment(w))
}

/// Programs that start other programs (shells, `env`, interpreters, package
/// launchers): a desktop entry naming one says nothing about the program.
fn is_generic_launcher(program: &str) -> bool {
    const LAUNCHERS: [&str; 24] = [
        "env", "sh", "bash", "dash", "zsh", "fish", "flatpak", "snap", "python", "python2", "python3", "perl", "ruby", "node", "nodejs", "java", "wine", "mono", "dotnet", "sudo", "pkexec", "xdg-open",
        "gio", "systemd-run",
    ];
    let name = program.rsplit('/').next().unwrap_or(program);
    // `python3.12`, `python3.12.1`: the interpreter with its version.
    let family = name.strip_prefix("python").is_some_and(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'));
    LAUNCHERS.contains(&name) || family
}

/// `NAME=value`, the words `env` takes before the program.
fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_root::fixture;

    fn describe(path: &str) -> Option<String> {
        description_in(&fixture("apps"), &["usr/share/applications".to_string(), "/usr/local/share/applications".to_string()], path)
    }

    #[test]
    fn a_program_with_a_desktop_entry_takes_its_comment_as_description() {
        assert_eq!(describe("/usr/lib/firefox/firefox").as_deref(), Some("Browse the World Wide Web"), "Exec with the full path");
    }

    #[test]
    fn a_program_named_without_a_path_in_the_entry_matches_by_its_file_name() {
        assert_eq!(describe("/usr/bin/gedit").as_deref(), Some("Text Editor"), "no comment: the generic name; Exec=gedit %U");
        assert_eq!(describe("/usr/bin/vlc").as_deref(), Some("VLC media player"), "no comment and no generic name: the name; quoted Exec");
    }

    #[test]
    fn an_env_prefix_and_other_groups_do_not_hide_the_program() {
        assert_eq!(describe("/usr/bin/gimp").as_deref(), Some("Create images and edit photographs"), "Exec=env GDK_BACKEND=x11 gimp");
        assert_eq!(describe("/usr/bin/other"), None, "an entry's Actions group is not the entry");
    }

    #[test]
    fn a_full_path_match_wins_over_a_file_name_match() {
        assert_eq!(describe("/opt/tool/tool").as_deref(), Some("The tool in /opt"));
        assert_eq!(describe("/usr/bin/tool").as_deref(), Some("A tool by name"));
    }

    #[test]
    fn an_entry_that_starts_a_generic_launcher_gives_its_description_to_no_program_of_that_name() {
        for program in ["/usr/bin/flatpak", "/usr/bin/python3.12", "/usr/bin/sh", "/usr/bin/env"] {
            assert_eq!(describe(program), None, "{program}");
        }
        assert_eq!(describe("/usr/bin/gedit").as_deref(), Some("Text Editor"), "an entry that names its own program still describes it");
    }

    #[test]
    fn an_entry_in_a_subfolder_describes_its_program_too() {
        let dirs = ["usr/share/applications".to_string()];
        assert_eq!(description_in(&fixture("desktop-subfolders"), &dirs, "/usr/bin/kate").as_deref(), Some("Advanced text editor"), "kde4/kate.desktop");
    }

    #[test]
    fn a_program_without_an_entry_has_no_description() {
        assert_eq!(describe("/usr/bin/ssh"), None);
        assert_eq!(describe(""), None);
        assert_eq!(describe("/usr/bin/"), None);
    }

    #[test]
    fn the_entries_are_read_from_the_users_the_systems_and_flatpaks_folders() {
        let env = |name: &str| match name {
            "HOME" => Some("/home/me".to_string()),
            "XDG_DATA_DIRS" => Some("/usr/share:/opt/share/".to_string()),
            _ => None,
        };
        assert_eq!(
            application_dirs(&env),
            ["/home/me/.local/share/applications", "/usr/share/applications", "/opt/share/applications", "/var/lib/flatpak/exports/share/applications"]
        );
        assert_eq!(
            application_dirs(&|_| None),
            ["/usr/local/share/applications", "/usr/share/applications", "/var/lib/flatpak/exports/share/applications"],
            "the defaults of the desktop specification"
        );
    }
}
