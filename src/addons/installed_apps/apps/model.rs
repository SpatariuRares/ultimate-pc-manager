//! An installed app and the source it was listed from.

use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Registry,
    #[cfg_attr(not(windows), allow(dead_code))] // only the Windows inventory finds MSI products
    Msi,
    Msix,
    /// macOS: an app bundle in an application folder.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Bundle,
    /// macOS: a bundle with a Mac App Store receipt.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    AppStore,
    /// macOS: a Homebrew cask (its token in [`App::package`]).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Cask,
    /// Linux: a package of pacman's local database (AUR packages too).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Pacman,
    /// Linux: a package of dpkg's database (apt).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Dpkg,
    /// Linux: a package of the rpm database (dnf or zypper).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Rpm,
    /// Linux: a Flatpak app or runtime.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Flatpak,
    /// Linux: a Snap.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Snap,
    /// Linux: a desktop entry no package owns (an AppImage or another
    /// program installed by hand).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    DesktopEntry,
}

impl Source {
    /// An app from a store (the Microsoft Store, the Mac App Store): what
    /// the "Store apps" group lists.
    pub fn is_store(self) -> bool {
        matches!(self, Source::Msix | Source::AppStore | Source::Flatpak | Source::Snap)
    }

    /// A Linux source: the catalog its install-queue items and its
    /// uninstall target name ("pacman", "flatpak", …); `None` elsewhere.
    pub fn catalog(self) -> Option<&'static str> {
        Some(match self {
            Source::Pacman => "pacman",
            Source::Dpkg => "dpkg",
            Source::Rpm => "rpm",
            Source::Flatpak => "flatpak",
            Source::Snap => "snap",
            Source::DesktopEntry => "desktop",
            _ => return None,
        })
    }

    /// A Linux source as the uninstaller knows it; `None` elsewhere.
    pub fn package_source(self) -> Option<PackageSource> {
        Some(match self {
            Source::Pacman => PackageSource::Pacman,
            Source::Dpkg => PackageSource::Dpkg,
            Source::Rpm => PackageSource::Rpm,
            Source::Flatpak => PackageSource::Flatpak,
            Source::Snap => PackageSource::Snap,
            Source::DesktopEntry => PackageSource::DesktopEntry,
            _ => return None,
        })
    }

    /// The key of this Linux source's row `id` (`pacman\firefox`): the one
    /// place the rows' keys are made.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn row_key(self, id: &str) -> String {
        format!("{}\\{id}", self.catalog().unwrap_or_default())
    }

    /// Registered in the uninstall list: a classic installer or an MSI.
    fn is_registered(self) -> bool {
        matches!(self, Source::Registry | Source::Msi)
    }

    /// Its label on the page: [`Source::english_label`], with the words that are
    /// not a program's name in the active language.
    pub fn label(self) -> &'static str {
        match self {
            Source::Registry => tr("installedApps.source.registry"),
            Source::Bundle => tr("installedApps.source.bundle"),
            Source::Cask => tr("installedApps.source.cask"),
            Source::DesktopEntry => tr("installedApps.source.desktopEntry"),
            other => other.english_label(),
        }
    }

    /// Its label in English, for the system report and the CSV export.
    pub fn english_label(self) -> &'static str {
        match self {
            Source::Registry => "Registry",
            Source::Msi => "MSI",
            Source::Msix => "MSIX",
            Source::Bundle => "App bundle",
            Source::AppStore => "Mac App Store",
            Source::Cask => "Homebrew cask",
            Source::Pacman => "pacman",
            Source::Dpkg => "apt",
            Source::Rpm => "dnf/zypper",
            Source::Flatpak => "Flatpak",
            Source::Snap => "Snap",
            Source::DesktopEntry => "Desktop entry",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct App {
    /// Unique: "HKLM\<subkey>", "HKLM32\<subkey>", "HKCU\<subkey>" or
    /// "MSIX\<package full name>".
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// "yyyy-mm-dd", or empty.
    pub installed: String,
    /// Bytes the app reported to Windows (EstimatedSize).
    pub size_reported: u64,
    /// Bytes found in its folder, once measured.
    pub size_measured: Option<u64>,
    pub location: String,
    pub icon: String,
    pub uninstall: String,
    pub modify: String,
    pub no_remove: bool,
    pub no_modify: bool,
    pub no_repair: bool,
    /// MSI product code ("{…}") when Windows Installer manages it.
    pub msi_code: String,
    pub source: Source,
    /// What the Scope column shows: installed for the current user, else
    /// for the whole machine.
    pub user_scope: bool,
    pub bits32: bool,
    pub about_url: String,
    pub help_url: String,
    /// Store apps: package full name and family name.
    pub package: String,
    pub family: String,
    /// Unix seconds of the last time Start, the taskbar or Explorer opened it.
    pub last_used: Option<i64>,
    pub launches: u32,
    /// winget's id for it, when winget recognises it.
    pub winget_id: String,
    /// A newer version winget offers.
    pub available: String,
    pub winget_source: String,
    /// Linux: it owns a visible desktop entry (what the "desktop apps"
    /// view lists); Flatpak, Snap and desktop-entry rows always do.
    pub desktop_app: bool,
    /// Linux package rows: the desktop entries the package installed, as
    /// its source recorded them (relative to the root, visible or not). An
    /// entry no row records is hand-installed, unless rpm could not say no
    /// package owns it.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub entries: Vec<String>,
    /// Linux: why the row offers no Uninstall and no Update here, in a
    /// sentence; none when it offers them. A package its source can't
    /// change on this system (no front end, a system image, a Flatpak
    /// system installation moved by `FLATPAK_SYSTEM_DIR`), or a desktop
    /// entry neither the user nor root removes (another user's, a read-only
    /// store's). [`App::uninstall_blocker`] reports it first and
    /// no newer version is given to it.
    pub blocked: Option<String>,
    /// Linux: the file of the desktop entry the row is named after, as the
    /// system names it; empty when it has none.
    pub entry: String,
    /// Linux desktop-entry rows: the files Uninstall moves to the trash
    /// (the entry, and the AppImage it starts).
    pub files: Vec<String>,
    /// Linux: its source holds it at its version (dpkg: `apt-mark hold`),
    /// so an update of the system leaves it as it is.
    pub held: bool,
    /// Linux package rows: where its source's commands act, the
    /// system's installation (through pkexec), the user's own or a Flatpak
    /// installation configured besides those (named on the row).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub installation: Installation,
}

impl App {
    pub fn size(&self) -> u64 {
        self.size_measured.unwrap_or(self.size_reported)
    }

    /// The Scope column of the CSV export, in English.
    pub fn scope_label(&self) -> &'static str {
        if self.user_scope {
            "Current user"
        } else {
            "Machine"
        }
    }

    /// The side panel's Scope row: [`App::scope_label`], plus "32-bit" when the entry comes from the 32-bit registry
    /// view.
    pub fn scope_text(&self) -> String {
        let mut text = String::from(if self.user_scope { tr("installedApps.scope.user") } else { tr("installedApps.scope.machine") });
        if self.bits32 {
            text.push_str(" \u{00b7} 32-bit");
        }
        text
    }

    /// The uninstall registry subkey the entry was read from (e.g.
    /// "Audacity_is1"); empty for Store apps, which have none.
    pub fn registry_key(&self) -> &str {
        if self.source == Source::Msix || self.source.catalog().is_some() {
            return "";
        }
        self.key.split_once('\\').map(|(_, sub)| sub).unwrap_or("")
    }

    /// What removes it, as Copy details and the CSV show it: a Store app's
    /// package, else the uninstall command it registered.
    pub fn uninstall_text(&self) -> &str {
        match self.source {
            Source::Msix | Source::Cask | Source::Pacman | Source::Dpkg | Source::Rpm | Source::Flatpak | Source::Snap => &self.package,
            Source::Bundle | Source::AppStore | Source::DesktopEntry => &self.location,
            Source::Registry | Source::Msi => &self.uninstall,
        }
    }

    /// A macOS app: a bundle, a Mac App Store app or a Homebrew cask.
    pub fn is_mac_app(&self) -> bool {
        matches!(self.source, Source::Bundle | Source::AppStore | Source::Cask)
    }

    /// A newer version is known: from winget, or from the row's own Linux
    /// source.
    pub fn has_update(&self) -> bool {
        !self.available.is_empty() && (!self.winget_id.is_empty() || self.source.catalog().is_some())
    }

    /// Why it can't be uninstalled, if it can't.
    pub fn uninstall_blocker(&self) -> Option<String> {
        if let Some(why) = &self.blocked {
            return Some(why.clone());
        }
        if let Some(why) = super::super::words::WORDS.essential_package.filter(|_| self.no_remove && self.source.package_source().is_some()) {
            return Some(tf(why, &[("name", &self.name)]));
        }
        if self.no_remove {
            return Some(tf("installedApps.blocker.noRemove", &[("name", &self.name)]));
        }
        if self.source.is_registered() && self.uninstall.trim().is_empty() && self.msi_code.is_empty() {
            return Some(not_registered(&self.name));
        }
        None
    }

    /// The app as an item of the install queue: (catalog, id).
    pub fn queue_item(&self) -> (String, String) {
        match self.source {
            Source::Msix => ("msix".into(), self.package.clone()),
            // The Package Manager's catalog of casks: the same id there.
            Source::Cask => ("cask".into(), self.package.clone()),
            Source::Bundle | Source::AppStore => ("bundle".into(), self.location.clone()),
            Source::Pacman | Source::Dpkg | Source::Rpm | Source::Flatpak | Source::Snap | Source::DesktopEntry => (self.source.catalog().unwrap_or_default().into(), self.package.clone()),
            Source::Registry | Source::Msi => ("registry".into(), self.key.clone()),
        }
    }

    /// What its Linux source's command takes: the package id, or a desktop
    /// entry's files (the entry and the AppImage it starts).
    pub fn package_ids(&self) -> Vec<String> {
        if self.source == Source::DesktopEntry {
            return self.files.clone();
        }
        vec![self.package.clone()]
    }

    /// What the platform's uninstaller removes for this app.
    pub fn uninstall_target(&self) -> Target {
        if self.source == Source::Msix {
            Target::Msix { package: self.package.clone() }
        } else if let Some(source) = self.source.package_source() {
            Target::Package { source, ids: self.package_ids(), installation: self.installation.clone() }
        } else {
            Target::Registry { key: self.key.clone(), command: self.uninstall.clone(), msi_code: self.msi_code.clone() }
        }
    }

    pub fn can_modify(&self) -> bool {
        self.source.is_registered() && !self.no_modify && (!self.modify.trim().is_empty() || !self.msi_code.is_empty())
    }

    pub fn can_repair(&self) -> bool {
        !self.msi_code.is_empty() && !self.no_repair
    }

    /// The folder its files live in, when it is specific to this app.
    pub fn folder(&self) -> Option<String> {
        // A macOS app is its bundle (or its cask's folder); a Flatpak its
        // deployment folder; a desktop entry's is the folder of its program.
        if self.is_mac_app() || matches!(self.source, Source::Flatpak | Source::DesktopEntry) {
            return (!self.location.is_empty() && std::path::Path::new(&self.location).is_dir()).then(|| self.location.clone());
        }
        let loc = clean_path(&self.location);
        if specific_folder(&loc) {
            return Some(loc);
        }
        let icon = clean_path(&self.icon);
        let dir = parent_dir(&icon);
        specific_folder(&dir).then_some(dir)
    }
}
