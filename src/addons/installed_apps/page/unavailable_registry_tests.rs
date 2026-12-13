//! The page without the system's uninstall registry (issue #116).

use super::*;
use crate::availability::Availability;

/// The words of one frame of a page listing `Tool`, selected or ticked,
/// on a system with `availability`.
fn words_of_page(ticked: bool, availability: Availability) -> Vec<String> {
    let (ctx, _) = AddonContext::recording();
    let ctx = ctx.on(availability);
    let hub = Hub::new(ctx.clone());
    hub.lock().apps = vec![App { key: "HKLM\\Tool".into(), name: "Tool".into(), uninstall: "tool.exe /S".into(), ..Default::default() }];
    let mut page = AppsPage::new(hub, ctx);
    page.apps_ui.started = true;
    page.apps_ui.list_group = Some(ListGroup::All);
    page.apps_ui.show_tools = true;
    if ticked {
        page.apps_ui.checked.insert("HKLM\\Tool".into());
        page.apps_ui.checked.insert("HKLM\\Other".into());
        page.apps.lock().apps.push(App { key: "HKLM\\Other".into(), name: "Other".into(), uninstall: "other.exe /S".into(), ..Default::default() });
    } else {
        page.apps_ui.selected = Some("HKLM\\Tool".into());
    }
    let ui_ctx = crate::test_ui::context(crate::theme::Mode::Dark);
    crate::test_ui::texts(&crate::test_ui::run(&ui_ctx, (1500.0, 900.0), vec![], |ui| page.ui(ui)))
}

#[test]
fn the_page_speaks_italian_when_italian_is_chosen() {
    crate::i18n::apply_choice("it");
    let words = words_of_page(false, Availability::everything());
    crate::i18n::apply_choice("");
    for italian in ["Altre azioni", "Tutte le app", "App dello Store", "Applicazione", "Versione", "Dimensione", "Copia dettagli", "Disinstalla\u{2026}"] {
        assert!(words.iter().any(|w| w.starts_with(italian)), "{italian:?} is shown: {words:?}");
    }
    assert!(!words.iter().any(|w| w.starts_with("All apps") || w == "Copy details"), "no English left: {words:?}");
}

#[test]
fn an_unavailable_uninstall_registry_hides_the_uninstall_buttons_and_the_page_stays() {
    let uninstalls = |words: &[String]| words.iter().filter(|w| w.starts_with("Uninstall")).count();
    for ticked in [false, true] {
        assert!(uninstalls(&words_of_page(ticked, Availability::everything())) > 0, "the buttons are there when the registry is (ticked: {ticked})");
        let words = words_of_page(ticked, Availability::everything_without(&[SystemFacility::UninstallRegistry]));
        assert_eq!(uninstalls(&words), 0, "no uninstall offered (ticked: {ticked}): {words:?}");
        assert!(words.iter().any(|w| w == "Tool" || w.starts_with("Tool")), "the page and its apps stay (ticked: {ticked}): {words:?}");
    }
}
