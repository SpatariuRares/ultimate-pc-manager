//! The registry's pages: the core pages, the add-ons in menu order with their
//! shown names, and the ordered list of both.

use super::*;

/// A core page: always on, drawn by the app itself. The only place its id
/// and shown name are written down.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Core {
    Summary,
    Performance,
    Processes,
    SystemInfo,
    AppHistory,
    Startup,
    Users,
    Services,
    Settings,
}

impl Core {
    /// Every core page, in registry order.
    pub const ALL: [Core; 9] = [
        Core::Summary,
        Core::Performance,
        Core::Processes,
        Core::SystemInfo,
        Core::AppHistory,
        Core::Startup,
        Core::Users,
        Core::Services,
        Core::Settings,
    ];

    /// Stable identifier (saved in settings).
    pub const fn id(self) -> &'static str {
        match self {
            Core::Summary => "summary",
            Core::Performance => "performance",
            Core::Processes => "processes",
            Core::SystemInfo => "system-info",
            Core::AppHistory => "app-history",
            Core::Startup => "startup-apps",
            Core::Users => "users",
            Core::Services => "services",
            Core::Settings => "settings",
        }
    }

    /// The catalog key of its shown name.
    const fn key(self) -> &'static str {
        match self {
            Core::Summary => "shell.pages.summary",
            Core::Performance => "shell.pages.performance",
            Core::Processes => "shell.pages.processes",
            Core::SystemInfo => "shell.pages.systemInfo",
            Core::AppHistory => "shell.pages.appHistory",
            Core::Startup => "shell.pages.startup",
            Core::Users => "shell.pages.users",
            Core::Services => "shell.pages.services",
            Core::Settings => "shell.pages.settings",
        }
    }

    /// The shown name, in the active language.
    pub fn label(self) -> &'static str {
        crate::i18n::t(self.key())
    }

    /// The English name, whatever the language: what `--page` and the page
    /// names saved by older versions match.
    pub fn english_name(self) -> &'static str {
        crate::i18n::english(self.key())
    }

    /// Other names a page request may use: Colors, now part of
    /// Settings › Appearance, still opens Settings when a start page,
    /// last page or `--page` names it.
    pub const fn aliases(self) -> &'static [&'static str] {
        match self {
            Core::Settings => &["colors"],
            _ => &[],
        }
    }

    /// The core page with this id, if any.
    pub fn of(id: &str) -> Option<Core> {
        Core::ALL.into_iter().find(|c| c.id() == id)
    }
}

/// One page of the registry.
pub enum Entry {
    /// A core page: always on.
    Core(Core),
    /// An add-on: can be turned off.
    Addon(Box<dyn Addon>),
}

impl Entry {
    /// The page's stable identifier.
    pub fn id(&self) -> &'static str {
        match self {
            Entry::Core(core) => core.id(),
            Entry::Addon(a) => a.id(),
        }
    }

    /// The page's shown name.
    pub fn name(&self) -> &'static str {
        match self {
            Entry::Core(core) => core.label(),
            Entry::Addon(a) => a.name(),
        }
    }

    /// The page's English name (see [`english_name`]).
    pub fn english_name(&self) -> &'static str {
        match self {
            Entry::Core(core) => core.english_name(),
            Entry::Addon(a) => english_name(a.as_ref()),
        }
    }

    /// Other names a page request may use.
    pub fn aliases(&self) -> &'static [&'static str] {
        match self {
            Entry::Core(core) => core.aliases(),
            Entry::Addon(a) => a.aliases(),
        }
    }
}

/// Every add-on, in menu order: its id (the one [`Addon::id`] gives), its tier,
/// the catalog key of its name and how to make it. Adding an add-on is one
/// line here. Every add-on is free for now.
pub(super) const ADDONS: &[(&str, Tier, &str, fn() -> Box<dyn Addon>)] = &[
    ("power-freq", Tier::Free, "powerFreq.name", || Box::<power_freq::PowerFreq>::default()),
    ("flight-recorder", Tier::Free, "flightRecorder.name", || Box::<flight_recorder::FlightRecorder>::default()),
    ("connections", Tier::Free, "connections.name", || Box::<connections::Connections>::default()),
    ("installed-apps", Tier::Free, "installedApps.name", || Box::<installed_apps::InstalledApps>::default()),
    ("drivers", Tier::Free, "drivers.name", || Box::<drivers::Drivers>::default()),
    ("disk-space", Tier::Free, "diskSpace.name", || Box::<disk_space::DiskSpace>::default()),
    ("benchmarks", Tier::Free, "benchmarks.name", || Box::<benchmarks::Benchmarks>::default()),
    ("package-manager", Tier::Free, "packageManager.name", || Box::<package_manager::PackageManager>::default()),
    ("system-report", Tier::Free, "systemReport.name", || Box::<system_report::SystemReport>::default()),
];

/// The catalog key of the name of the add-on `id` (its row in [`ADDONS`]).
fn name_key(id: &str) -> Option<&'static str> {
    ADDONS.iter().find(|(i, ..)| *i == id).map(|(_, _, key, _)| *key)
}

/// The name of the add-on `id` in the active language; the id itself when
/// it has no row in [`ADDONS`].
pub fn shown_name(id: &'static str) -> &'static str {
    name_key(id).map_or(id, crate::i18n::t)
}

/// The English name of `addon`, for what stays English whatever the
/// language: the system report, and page names saved by older versions.
pub fn english_name(addon: &dyn Addon) -> &'static str {
    name_key(addon.id()).map_or_else(|| addon.name(), crate::i18n::english)
}

/// The ordered registry of every page: the core, then the add-ons.
pub fn registry() -> Vec<Entry> {
    let mut entries: Vec<Entry> = Core::ALL.into_iter().map(Entry::Core).collect();
    entries.extend(ADDONS.iter().map(|(.., make)| Entry::Addon(make())));
    entries
}
