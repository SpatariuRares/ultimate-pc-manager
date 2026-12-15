//! The Settings page's tests.

use super::*;

use crate::core_page::testing::{self, place};
use crate::sampler::Snapshot;
use crate::test_ui::{context, run, texts};
use crate::theme::Mode;
use egui::{Event, PointerButton};

#[test]
fn both_hiding_settings_are_on_the_settings_page_not_in_process_view() {
    const LABELS: [&str; 2] = ["Show Task Manager in Reports", "Hide Microsoft Services and Processes"];
    let ctx = context(Mode::Dark);
    let mut app = crate::app::TaskApp::headless(Settings::default(), Snapshot::default());
    app.page = crate::app::Page::Core(crate::addons::Core::Settings);
    let texts = texts(&run(&ctx, (1400.0, 2400.0), vec![], |ui| app.draw_page(ui, &mut Vec::new())));
    for label in LABELS {
        assert!(texts.iter().any(|t| t == label), "Settings shows {label}: {texts:?}");
    }
    assert!(texts.iter().any(|t| t.starts_with("Hides services and processes whose program file carries a verified Microsoft Windows signature")));
    let menu: Vec<&str> = crate::page_processes::process_view_items(&app.settings)
        .iter()
        .filter_map(|i| match i {
            crate::widgets::parts::DropItem::Item { label, .. } => Some(*label),
            crate::widgets::parts::DropItem::Separator => None,
        })
        .collect();
    assert!(LABELS.iter().all(|l| !menu.contains(l)), "Process View lists {menu:?}");
}

/// Clicks the button showing `word` and returns the link it asked for.
fn click(word: &str) -> Option<&'static str> {
    let ctx = context(Mode::Dark);
    let size = (1200.0, 200.0);
    let out = run(&ctx, size, vec![], |ui| {
        project_links(ui);
    });
    let at = place(&out, word);
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    run(&ctx, size, vec![Event::PointerMoved(at), press(true)], |ui| {
        project_links(ui);
    });
    let mut got = None;
    run(&ctx, size, vec![press(false)], |ui| got = project_links(ui));
    got
}

/// A Settings page over a host with every add-on on, drawn as the app
/// draws it.
struct Bench {
    page: SettingsPage,
    host: AddonHost,
    settings: Settings,
    availability: crate::availability::Availability,
    /// The CPU history lent to the page (the colour preview draws it).
    cpu: std::collections::VecDeque<f32>,
    ctx: egui::Context,
}

impl Bench {
    fn new() -> Self {
        Bench { page: SettingsPage::default(), host: AddonHost::from_section(&serde_json::json!({}), crate::availability::Availability::this_system()), settings: Settings::default(), availability: crate::availability::Availability::everything(), cpu: Default::default(), ctx: context(Mode::Dark) }
    }

    fn frame(&mut self, events: Vec<Event>) -> (egui::FullOutput, Vec<Action>) {
        let snapshot = Snapshot::default();
        let lent = testing::Lent { availability: self.availability, cpu: self.cpu.clone(), ..Default::default() };
        let page_ctx = lent.ctx(&self.settings, &snapshot);
        let mut actions = Vec::new();
        let (page, host) = (&mut self.page, &mut self.host);
        let out = run(&self.ctx, (1335.0, 1400.0), events, |ui| page.draw_with_addons(ui, &page_ctx, host, &mut actions));
        (out, actions)
    }

    /// The words Settings draws. Twice: the category list shows last
    /// frame's search counts.
    fn words(&mut self) -> Vec<String> {
        self.frame(vec![]);
        texts(&self.frame(vec![]).0)
    }

    /// Clicks the text `word`; what the frame of the release queued.
    fn click(&mut self, word: &str) -> Vec<Action> {
        self.words();
        let at = place(&self.frame(vec![]).0, word);
        let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![Event::PointerMoved(at), press(true)]);
        self.frame(vec![press(false)]).1
    }
}

#[test]
fn settings_shows_the_chosen_category_and_every_add_on_that_is_on_in_the_list() {
    let mut b = Bench::new();
    let words = b.words();
    for w in ["App", "General", "Appearance", "Add-ons", "Manage", "About & support", "Real-time update speed", "Always on top"] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
    for (_, name, _) in b.host.settings_addons() {
        assert!(words.iter().any(|x| x == name), "{name} is listed");
    }
    assert!(!words.iter().any(|w| w == "App theme"), "Appearance is not shown with General");
    b.page.cat = SettingsCat::Addon("disk-space");
    let words = b.words();
    assert!(words.iter().any(|w| w == "Open Disk Space") && words.iter().any(|w| w == "History folder"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Real-time update speed"));
}

#[test]
fn general_shows_the_process_list_rate_while_minimized_at_5_s() {
    let mut b = Bench::new();
    let words = b.words();
    for w in ["Process list while minimized", "Every 5 s"] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
}

#[test]
fn a_search_shows_every_matching_setting_across_categories_or_says_none_matches() {
    let mut b = Bench::new();
    b.page.query = "summary".into();
    let words = b.words();
    let tiles = words.iter().filter(|w| *w == "Show a tile on Summary").count();
    assert!(tiles >= 2, "tiles of several add-ons: {words:?}");
    assert!(!words.iter().any(|w| w == "Always on top"));
    assert_eq!(b.page.counts.get("general"), Some(&0));
    b.page.query = "no such setting".into();
    let words = b.words();
    assert!(words.iter().any(|w| w == "No setting matches \u{201c}no such setting\u{201d}."), "{words:?}");
}

#[test]
fn settings_offers_the_repository_and_a_donation_link() {
    let ctx = context(Mode::Light);
    let out = run(&ctx, (1200.0, 200.0), vec![], |ui| {
        project_links(ui);
    });
    let words = texts(&out);
    assert!(words.iter().any(|w| w == "GitHub"), "{words:?}");
    assert!(words.iter().any(|w| w == "Buy me a coffee"), "{words:?}");
    assert_eq!(click("GitHub"), Some("https://github.com/SpatariuRares/ultimate-pc-manager"));
    assert_eq!(click("Buy me a coffee"), Some("https://buymeacoffee.com/spatariurares"));
}

#[test]
fn settings_general_has_the_switches_of_processes() {
    let words = Bench::new().words();
    for w in ["Highlight Process Updates", "Show Task Manager in Reports", "Hide Microsoft Services and Processes", "Ask before applying Efficiency mode"] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
}

#[test]
fn settings_general_has_the_ai_clients_switch_off() {
    let words = Bench::new().words();
    let at = words.iter().position(|x| x == "Answer AI clients (MCP)").unwrap_or_else(|| panic!("the switch in {words:?}"));
    assert!(words.iter().any(|x| x == tr("settings.general.aiClients.answerNote")), "{words:?}");
    assert_eq!(words[at..].iter().find(|x| *x == "On" || *x == "Off").map(String::as_str), Some("Off"), "{words:?}");
}

const COMMAND: &str = "/opt/upm/ultimate-pc-manager --mcp";

fn ai_bench(status: Status) -> Bench {
    let mut b = Bench::new();
    b.page.ai_clients.shown = AiClients { status, command: Some(COMMAND.into()) };
    b
}

#[test]
fn settings_general_shows_the_command_line_for_an_ai_client_and_copies_it() {
    let mut b = ai_bench(Status::Off);
    let words = b.words();
    assert!(words.iter().any(|w| w == COMMAND), "{words:?}");
    assert_eq!(b.click("Copy"), [Action::Copy(COMMAND.into())]);
    let words = b.words();
    assert!(words.iter().any(|w| w == "Copied") && !words.iter().any(|w| w == "Copy"), "the button says it copied: {words:?}");
}

#[test]
fn the_copy_button_says_copied_for_a_moment_after_a_click() {
    assert_eq!(copy_word(None, 5.0), "Copy");
    assert_eq!(copy_word(Some(5.0), 5.0), "Copied");
    assert_eq!(copy_word(Some(5.0), 5.0 + COPIED_FOR - 0.01), "Copied");
    assert_eq!(copy_word(Some(5.0), 5.0 + COPIED_FOR + 0.01), "Copy");
}

#[test]
fn settings_general_says_what_the_endpoint_is_doing_with_a_coloured_dot() {
    let t = Theme::of(Mode::Dark);
    for (status, said, dot) in [
        (Status::Off, "Not answering", t.faint),
        (Status::Listening(0), "Waiting for an AI client", t.amber),
        (Status::Listening(1), "1 AI client connected", t.green),
        (Status::Listening(3), "3 AI clients connected", t.green),
        (Status::Failed("AI clients (MCP) could not be answered: busy".into()), "Could not start", t.red),
    ] {
        assert_eq!(status_look(&status, &t).1, dot, "{status:?}");
        let words = ai_bench(status.clone()).words();
        assert!(words.iter().any(|w| w == said), "{status:?} says {said:?}: {words:?}");
    }
}

#[test]
fn a_start_failure_is_explained_in_a_warm_note() {
    let mut b = ai_bench(Status::Failed("AI clients (MCP) could not be answered: busy".into()));
    b.words();
    let out = b.frame(vec![]).0;
    let note = texts(&out).into_iter().find(|w| w.starts_with("AI clients (MCP) could not be answered: busy")).expect("the reason is shown");
    assert!(note.ends_with("Turn the switch off and on to try again."), "{note:?}");
    let warm = Theme::of(Mode::Dark).warm_note;
    let fills = crate::test_ui::flat_shapes(&out).into_iter().filter_map(|s| match s {
        egui::Shape::Rect(r) => Some(r.fill),
        _ => None,
    });
    assert!(fills.into_iter().any(|f| f == warm), "on the warm note's fill");
}

#[test]
fn the_command_line_sits_in_the_text_well() {
    let mut b = ai_bench(Status::Off);
    b.words();
    let well = Theme::of(Mode::Dark).well;
    let fills: Vec<_> = crate::test_ui::flat_shapes(&b.frame(vec![]).0).into_iter().filter_map(|s| match s {
        egui::Shape::Rect(r) => Some(r.fill),
        _ => None,
    }).collect();
    assert!(fills.contains(&well), "{fills:?}");
}

#[test]
fn without_a_place_for_the_endpoint_the_ai_clients_feature_is_hidden() {
    let words = ai_bench(Status::Unavailable).words();
    for w in ["AI clients", "Answer AI clients (MCP)", COMMAND, "Copy"] {
        assert!(!words.iter().any(|x| x == w), "{w:?} hidden: {words:?}");
    }
    assert!(words.iter().any(|x| x == "Always on top"), "the rest stays: {words:?}");
}

#[test]
fn without_the_apps_path_the_command_line_is_not_shown() {
    let mut b = ai_bench(Status::Off);
    b.page.ai_clients.shown.command = None;
    let words = b.words();
    assert!(words.iter().any(|x| x == "Answer AI clients (MCP)"), "{words:?}");
    assert!(!words.iter().any(|x| x == "Copy"), "{words:?}");
}

#[test]
fn on_this_system_the_hide_microsoft_switch_shows_only_on_windows() {
    let mut bench = Bench::new();
    bench.availability = crate::availability::Availability::this_system();
    let words = bench.words();
    assert_eq!(words.iter().any(|x| x == "Hide Microsoft Services and Processes"), cfg!(windows), "{words:?}");
}

#[test]
fn the_switches_of_a_missing_facility_are_hidden() {
    use crate::availability::{Availability, SystemFacility};
    let mut bench = Bench::new();
    bench.availability = Availability::everything_without(&[SystemFacility::MicrosoftSignatures, SystemFacility::ProcessEfficiency]);
    let words = bench.words();
    for w in ["Hide Microsoft Services and Processes", "Ask before applying Efficiency mode"] {
        assert!(!words.iter().any(|x| x == w), "{w:?} hidden: {words:?}");
    }
    assert!(words.iter().any(|x| x == "Highlight Process Updates"), "the others stay: {words:?}");
}
#[test]
fn a_setting_changed_is_asked_of_the_app_as_a_change_from_the_settings_drawn() {
    let mut b = Bench::new();
    b.settings.dark = true;
    b.click("Appearance");
    let before = b.settings.clone();
    let mut expected = before.clone();
    expected.set_dark(false);
    assert_eq!(b.click("Light"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
}

#[test]
fn with_chinese_and_no_chinese_font_the_language_picker_says_so_in_english() {
    use crate::cjk_font::{set_status, Status};
    let missing = |words: &[String]| words.iter().any(|w| w.contains("No Chinese font was found on this system"));
    let mut b = Bench::new();
    b.click("Appearance");
    set_status(&b.ctx, Status::Missing);
    assert!(!missing(&b.words()), "English draws fine: no notice");
    crate::i18n::apply_choice("zh");
    let words = b.words();
    set_status(&b.ctx, Status::Loaded);
    let loaded = b.words();
    crate::i18n::apply_choice("");
    assert!(missing(&words), "{words:?}");
    assert!(!missing(&loaded), "a Chinese font found: no notice");
}

#[test]
fn a_frame_with_nothing_changed_asks_nothing() {
    let mut b = Bench::new();
    b.words();
    assert!(b.frame(vec![]).1.is_empty());
}

#[test]
fn reset_to_defaults_asks_for_the_defaults_and_keeps_the_add_on_choices() {
    let mut b = Bench::new();
    b.settings.fahrenheit = true;
    b.settings.addons = serde_json::json!({"disk-space": {"on": false}});
    let mut expected = Settings::default();
    expected.addons = b.settings.addons.clone();
    let before = b.settings.clone();
    assert_eq!(b.click("Reset to defaults"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
}

#[test]
fn manage_opens_add_ons_and_the_settings_crumb_leads_back() {
    let mut b = Bench::new();
    assert!(!b.page.showing_addons());
    b.click("Manage");
    assert!(b.page.showing_addons());
    let words = b.words();
    assert!(words.iter().any(|w| w == "Core, always on"), "{words:?}");
    assert!(!words.iter().any(|w| w == "Real-time update speed"));
    b.click("Settings");
    assert!(!b.page.showing_addons());
}

#[test]
fn a_page_opened_on_add_ons_draws_them_without_a_click() {
    let mut b = Bench::new();
    b.page.open_addons(Some("disk-space"));
    let words = b.words();
    assert!(words.iter().any(|w| w == "Core, always on"), "{words:?}");
}

#[test]
fn without_the_add_on_host_settings_draws_the_apps_own_categories() {
    let drawn = testing::draw(&mut SettingsPage::default(), &Settings::default(), &Snapshot::default());
    for w in ["General", "Appearance", "About & support", "Real-time update speed"] {
        assert!(drawn.texts.iter().any(|t| t == w), "{w:?} in {:?}", drawn.texts);
    }
    assert!(drawn.actions.is_empty());
}

/// The points of every polyline drawn, with its colour.
fn lines(out: &egui::FullOutput) -> Vec<(usize, egui::Color32)> {
    crate::test_ui::flat_shapes(out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Path(p) => match p.stroke.color {
                egui::epaint::ColorMode::Solid(c) => Some((p.points.len(), c)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn appearance_shows_the_graph_colours_and_says_when_they_are_the_default() {
    use crate::settings::GraphColor;
    let mut b = Bench::new();
    b.click("Appearance");
    let words = b.words();
    for w in ["GRAPH COLOURS", "Your graph colours are the default palette", "CPU", "Memory", "Disk", "Network", "Figures and values", "CPU graph", "In the colour saved here"] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
    GraphColor::Cpu.get_mut(&mut b.settings)[0] ^= 0x40;
    let words = b.words();
    assert!(words.iter().any(|x| x == "Your graph colours differ from the default palette"), "{words:?}");
}

#[test]
fn use_the_default_palette_everywhere_asks_the_app_for_the_original_colours() {
    use crate::settings::GraphColor;
    let mut b = Bench::new();
    *GraphColor::Cpu.get_mut(&mut b.settings) = [1, 2, 3];
    *GraphColor::Disk.get_mut(&mut b.settings) = [4, 5, 6];
    b.click("Appearance");
    let mut expected = b.settings.clone();
    for c in GraphColor::ALL {
        c.use_original(&mut expected);
    }
    let before = b.settings.clone();
    assert_eq!(b.click("Use the default palette everywhere"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
}

#[test]
fn use_default_on_one_graph_puts_back_only_its_colour() {
    use crate::settings::GraphColor;
    let mut b = Bench::new();
    *GraphColor::Cpu.get_mut(&mut b.settings) = [1, 2, 3];
    b.click("Appearance");
    let mut expected = b.settings.clone();
    GraphColor::Cpu.use_original(&mut expected);
    let before = b.settings.clone();
    assert_eq!(b.click("Use default"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
}

#[test]
fn the_cpu_preview_draws_the_cpu_history_in_the_colour_saved_here() {
    use crate::settings::GraphColor;
    let mut b = Bench::new();
    b.click("Appearance");
    *GraphColor::Cpu.get_mut(&mut b.settings) = [10, 20, 30];
    b.cpu = [10.0, 50.0, 90.0].into();
    assert!(lines(&b.frame(vec![]).0).contains(&(3, egui::Color32::from_rgb(10, 20, 30))), "three samples in the saved colour");
    b.cpu.clear();
    assert!(!lines(&b.frame(vec![]).0).iter().any(|l| l.1 == egui::Color32::from_rgb(10, 20, 30)), "no history, no line");
}

#[test]
fn find_a_setting_finds_a_graph_colour() {
    let mut b = Bench::new();
    b.page.query = "memory".into();
    let words = b.words();
    assert!(words.iter().any(|x| x == "Memory"), "{words:?}");
    assert!(!words.iter().any(|x| x == "GRAPH COLOURS"), "group headings hide while searching: {words:?}");
}

#[test]
fn each_graph_colour_row_is_marked_with_the_colour_saved_here() {
    use crate::settings::GraphColor;
    let mut b = Bench::new();
    b.click("Appearance");
    *GraphColor::Memory.get_mut(&mut b.settings) = [11, 22, 33];
    let out = b.frame(vec![]).0;
    let marks: Vec<egui::Rect> = crate::test_ui::flat_shapes(&out)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if r.fill == egui::Color32::from_rgb(11, 22, 33) => Some(r.rect),
            _ => None,
        })
        .collect();
    assert!(marks.iter().any(|r| r.width() <= 4.5 && r.height() >= 20.0), "a thin bar in the saved colour: {marks:?}");
}

#[test]
fn general_offers_the_close_button_choice_and_says_how_to_quit() {
    let mut b = Bench::new();
    let words = b.words();
    for w in ["Close button", "Quit the app"] {
        assert!(words.iter().any(|x| x == w), "{w:?} in {words:?}");
    }
    assert!(words.iter().any(|x| x.contains("keeps running") && x.contains("File › Exit")), "{words:?}");
    let before = b.settings.clone();
    let mut expected = before.clone();
    expected.close_button = crate::settings::CloseButton::Minimize;
    b.click("Quit the app");
    assert_eq!(b.click("Minimize the window"), [Action::ChangeSettings(crate::settings::SettingsChange::new(&before, expected))]);
}
