//! The host's tests: the registry, capabilities, sensors, hooks and saved
//! state; each topic has its own file below.

use super::*;
use crate::platform::PageContext;
use crate::test_paths::host as fixture;
use crate::sampler::Snapshot;
use crate::settings::Settings;
use serde_json::json;

/// The hooks every test add-on shares: its id, name and description,
/// no requirements, no consumption, free.
macro_rules! test_addon {
    ($id:literal, $name:literal, $description:literal) => {
        fn id(&self) -> &'static str {
            $id
        }
        fn name(&self) -> &'static str {
            $name
        }
        fn description(&self) -> &'static str {
            $description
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
    };
}

mod capabilities;
/// The contract every registered add-on keeps. Each test loops over the
/// registry, so a new add-on is covered without new tests.
mod contract;
mod hooks;
mod registry;
mod sensors;

/// Runs one windowless egui frame with a page context.
fn frame(mut f: impl FnMut(&mut egui::Ui, &mut PageContext)) {
    let (settings, sample) = (Settings::default(), Snapshot::default());
    let ctx = egui::Context::default();
    // The app's faces, as at start-up: pages draw in them.
    crate::theme::install_fonts(&ctx);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| f(ui, &mut PageContext::new(&settings, &sample)));
    });
}

#[test]
fn every_registry_row_names_the_id_of_the_add_on_it_makes() {
    for (id, tier, _, make) in ADDONS {
        let addon = make();
        assert_eq!(*id, addon.id(), "the row's id is the add-on's");
        assert_eq!(tier_of(id), *tier, "its tier is read from the row");
    }
}

/// An add-on owning the files under `C:\Apps\Tool` (as "Tool"); notes
/// what it was asked to reveal.
struct Owns(std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>);

impl Addon for Owns {
    test_addon!("owns", "Owns", "Owns a folder.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        match asked {
            Asked::PathOwner => Some(Capability::PathOwner(self)),
            _ => None,
        }
    }
}

impl PathOwner for Owns {
    fn owner_of(&self, path: &std::path::Path) -> Option<String> {
        path.starts_with(fixture("C:\\Apps\\Tool")).then(|| "Tool".to_string())
    }
    fn reveal(&mut self, path: &std::path::Path) {
        self.0.lock().unwrap().push(path.to_path_buf());
    }
}

/// An add-on whose page asks who owns `C:\Apps\Tool\tool.exe`.
struct Asks(std::sync::Arc<std::sync::Mutex<Option<crate::platform::Owner>>>);

impl Addon for Asks {
    test_addon!("asks", "Asks", "Asks who owns a file.");
    fn ui(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
        *self.0.lock().unwrap() = page.owner_of(std::path::Path::new(fixture("C:\\Apps\\Tool\\tool.exe")));
        page.actions.push(crate::platform::Action::Say("asked".into()));
    }
}

#[test]
fn a_page_links_to_the_row_of_another_addon_only_while_that_addon_is_on() {
    let (asked, revealed) = (std::sync::Arc::default(), std::sync::Arc::default());
    use std::sync::Arc;
    let entries = vec![Entry::Addon(Box::new(Asks(Arc::clone(&asked)))), Entry::Addon(Box::new(Owns(Arc::clone(&revealed))))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    let mut said = 0;
    frame(|ui, page| {
        host.ui("asks", ui, page);
        said = page.actions.len();
    });
    let owner = asked.lock().unwrap().clone().expect("owned while on");
    assert_eq!((owner.addon, owner.page, owner.label.as_str()), ("owns", "Owns", "Tool"));
    assert_eq!(said, 1, "the page's own actions reach the app");
    let file = std::path::Path::new(fixture("C:\\Apps\\Tool\\tool.exe"));
    assert!(host.reveal("owns", file));
    assert_eq!(*revealed.lock().unwrap(), vec![file.to_path_buf()]);

    host.set_enabled("owns", false);
    frame(|ui, page| {
        host.ui("asks", ui, page);
    });
    assert_eq!(*asked.lock().unwrap(), None, "no link to an add-on that is off");
    assert!(!host.reveal("owns", file), "nor a reveal");
    assert_eq!(revealed.lock().unwrap().len(), 1);
}

/// Offers a report section and counts how often it is asked for it.
struct Reports(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl Addon for Reports {
    test_addon!("reports", "Reports", "Offers a report section.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn offers(&mut self, asked: Asked) -> Option<Capability<'_>> {
        (asked == Asked::ReportSection).then_some(Capability::ReportSection(self))
    }
    fn report_section_title(&self) -> Option<&'static str> {
        Some("Things")
    }
}
impl ReportSection for Reports {
    fn report_section(&mut self) -> report::Section {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        report::Section::new("Things", vec![report::Row::plain("A thing", "fine")])
    }
}

/// Asks the other add-ons for their report parts while it draws.
struct AsksReports(std::sync::Arc<std::sync::Mutex<crate::platform::ReportParts>>);
impl Addon for AsksReports {
    test_addon!("asks-reports", "Asks reports", "Asks for report sections.");
    fn ui(&mut self, _: &mut egui::Ui, page: &mut PageContext) {
        *self.0.lock().unwrap() = page.report_parts();
    }
}

#[test]
fn a_report_section_is_asked_only_of_an_addon_that_is_on_and_listed_not_available_while_off() {
    use std::sync::Arc;
    let (asked, parts) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Arc::default());
    let entries = vec![Entry::Addon(Box::new(AsksReports(Arc::clone(&parts)))), Entry::Addon(Box::new(Reports(Arc::clone(&asked))))];
    let (mut host, _) = AddonHost::for_tests_with(entries, &json!({}));
    frame(|ui, page| {
        host.ui("asks-reports", ui, page);
    });
    let on = parts.lock().unwrap().clone();
    assert_eq!(on.sections, [report::Section::new("Things", vec![report::Row::plain("A thing", "fine")])]);
    assert!(on.unavailable.is_empty());
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);

    host.set_enabled("reports", false);
    frame(|ui, page| {
        host.ui("asks-reports", ui, page);
    });
    let off = parts.lock().unwrap().clone();
    assert!(off.sections.is_empty(), "no section from an add-on that is off");
    assert_eq!(off.unavailable, [report::Unavailable { addon: "reports", title: "Things".into(), reason: "The Reports add-on is off.".into() }]);
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "an add-on that is off is not asked");
}

#[test]
fn the_drivers_and_installed_apps_offer_a_section_named_for_the_report() {
    let host = AddonHost::standard();
    let titles: Vec<_> = host.slots.iter().filter_map(|s| match &s.entry {
        Entry::Addon(a) => a.report_section_title().map(|t| (a.id(), t)),
        Entry::Core(_) => None,
    }).collect();
    assert_eq!(titles, [("installed-apps", "Installed apps"), ("drivers", "Drivers with problems")]);
}

/// Draws the page `id` for one frame and ends the frame.
fn draw_page(host: &mut AddonHost, id: &str) {
    draw_page_with(host, id, &Snapshot::default());
}

/// An add-on that notes which of its hooks the host called.
struct Spy(std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>);

impl Addon for Spy {
    test_addon!("spy", "Spy", "Notes its hooks.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {
        self.0.lock().unwrap().push("page");
    }
    fn refresh(&mut self) {
        self.0.lock().unwrap().push("refresh");
    }
    fn summary(&mut self, _: &mut egui::Ui, _: &mut PageContext) {
        self.0.lock().unwrap().push("summary");
    }
    fn settings_section(&mut self, _: &mut egui::Ui, _: &mut PageContext) {
        self.0.lock().unwrap().push("settings");
    }
    fn on_sample(&mut self, _: &Snapshot) {
        self.0.lock().unwrap().push("sample");
    }
    fn status_bar(&mut self, _: &mut egui::Ui, _: &mut PageContext) {
        self.0.lock().unwrap().push("status");
    }
    fn page_hidden(&mut self) {
        self.0.lock().unwrap().push("hidden");
    }
    fn summary_hidden(&mut self) {
        self.0.lock().unwrap().push("tile hidden");
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["the-spy"]
    }
    fn command_line(&mut self, args: &[String]) -> bool {
        if args.iter().any(|a| a == "--scan") {
            self.0.lock().unwrap().push("--scan");
        }
        args.iter().any(|a| a == "--spy-page")
    }
}
