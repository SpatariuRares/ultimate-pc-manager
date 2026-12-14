//! A pretend add-on for the tests: it shows that adding an add-on needs only
//! its own module and one line in the registry (see `test_registry`). It
//! implements just what every add-on must, so the defaults of every
//! optional hook (icon included) are used.

use crate::addons::{Addon, Asked, Capability, Consumption, Declared, DiskReader, Entry, ProcessSampleReader, Requirements, System, Tier};
use crate::platform::PageContext;

/// The pretend add-on: only the required methods.
#[derive(Default)]
pub struct Fake;

impl Addon for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn name(&self) -> &'static str {
        "Fake"
    }
    fn description(&self) -> &'static str {
        "Pretends to be an add-on."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "Never" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut PageContext) {
        ui.label("Fake page");
    }
}

/// The id of the add-on designed for Linux only.
pub const LINUX_ONLY: &str = "linux-only";

/// A pretend add-on designed for one system only.
#[derive(Default)]
pub struct LinuxOnly;

impl Addon for LinuxOnly {
    fn id(&self) -> &'static str {
        LINUX_ONLY
    }
    fn name(&self) -> &'static str {
        "Linux only"
    }
    fn description(&self) -> &'static str {
        "Pretends to be designed for Linux only."
    }
    fn requirements(&self) -> Requirements {
        Requirements { systems: &[System::Linux], ..Requirements::default() }
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "Never" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut PageContext) {
        ui.label("Linux page");
    }
}

/// The id of the pretend add-on that reads the samples' drives and process
/// list.
pub const READER: &str = "fake-reader";

/// A pretend add-on that reads the mounted drives on its page, and, as its
/// settings say (`{ "background": bool, "summary": bool, "processes": bool }`),
/// reads the drives whatever is shown, shows them on Summary, or reads
/// every process sample.
#[derive(Default)]
pub struct Reader {
    settings: serde_json::Value,
}

impl Reader {
    fn says(&self, key: &str) -> bool {
        self.settings[key].as_bool().unwrap_or(false)
    }
}

impl DiskReader for Reader {
    fn reads_disks_in_background(&self) -> bool {
        self.says("background")
    }
    fn shows_disks_on_summary(&self) -> bool {
        self.says("summary")
    }
}

impl ProcessSampleReader for Reader {
    fn reads_process_samples(&self) -> bool {
        self.says("processes")
    }
}

impl Addon for Reader {
    fn id(&self) -> &'static str {
        READER
    }
    fn name(&self) -> &'static str {
        "Reader"
    }
    fn description(&self) -> &'static str {
        "Pretends to read the samples."
    }
    fn requirements(&self) -> Requirements {
        Requirements::default()
    }
    fn consumption(&self) -> Consumption {
        Consumption { cpu: Declared::NONE, network: Declared::NONE, disk: Declared::NONE, when: "Never" }
    }
    fn tier(&self) -> Tier {
        Tier::Free
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut PageContext) {
        ui.label("Reader page");
    }
    fn load_settings(&mut self, settings: &serde_json::Value) {
        self.settings = settings.clone();
    }
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::DiskReader => Some(Capability::DiskReader(self)),
            Asked::ProcessSampleReader => Some(Capability::ProcessSampleReader(self)),
            _ => None,
        }
    }
}

/// Only the pretend reader of the samples.
pub fn reader_registry() -> Vec<Entry> {
    vec![Entry::Addon(Box::<Reader>::default())]
}

/// The real registry plus the add-on designed for Linux only.
pub fn test_registry_with_linux_only() -> Vec<Entry> {
    let mut entries = crate::addons::registry();
    entries.push(Entry::Addon(Box::<LinuxOnly>::default()));
    entries
}

/// The real registry plus the fake add-on: the one line a new add-on adds.
pub fn test_registry() -> Vec<Entry> {
    let mut entries = crate::addons::registry();
    entries.push(Entry::Addon(Box::<Fake>::default()));
    entries
}
