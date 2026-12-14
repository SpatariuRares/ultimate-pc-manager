//! The registry and its saved state: ids, systems, the on/off section, the
//! add-ons' own settings, and the page that opens.

use super::*;

#[test]
fn ids_are_non_empty_and_unique() {
    let host = AddonHost::standard();
    let ids = host.ids();
    assert_eq!(ids.len(), 18);
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        assert!(!id.is_empty());
        assert!(seen.insert(id), "duplicate id {id}");
    }
}

#[test]
fn every_page_is_visible_by_default() {
    let host = AddonHost::standard();
    assert_eq!(host.visible(), host.ids());
    assert!(host.is_enabled("drivers"));
}

#[test]
fn turning_an_addon_off_hides_it_at_once() {
    let mut host = AddonHost::standard();
    assert!(host.set_enabled("drivers", false));
    assert!(!host.is_enabled("drivers"));
    assert!(!host.visible().contains(&"drivers"));
    assert!(host.visible().contains(&"installed-apps"));
    assert!(host.set_enabled("drivers", true));
    assert!(host.visible().contains(&"drivers"));
}

#[test]
fn the_core_cannot_be_turned_off() {
    let mut host = AddonHost::standard();
    for id in ["summary", "performance", "processes", "system-info", "app-history", "startup-apps", "users", "services", "settings"] {
        assert!(host.is_core(id), "{id} should be core");
        assert!(!host.set_enabled(id, false));
        assert!(host.is_enabled(id));
        assert!(host.visible().contains(&id));
    }
    assert_eq!(host.addons().count(), 9);
}

#[test]
fn a_system_specific_addon_is_listed_only_on_its_systems() {
    use crate::addons::fake::{test_registry_with_linux_only, LINUX_ONLY};
    for (system, listed) in [(System::Linux, true), (System::Windows, false), (System::MacOs, false)] {
        let (host, _) = AddonHost::for_tests_on(test_registry_with_linux_only(), system);
        assert_eq!(host.visible().contains(&LINUX_ONLY), listed, "sidebar on {system:?}");
        assert_eq!(host.addons().any(|(a, _)| a.id() == LINUX_ONLY), listed, "Settings > Add-ons on {system:?}");
        assert_eq!(host.is_enabled(LINUX_ONLY), listed, "{system:?}");
        assert_eq!(host.resolve_page(LINUX_ONLY) == LINUX_ONLY, listed, "--page on {system:?}");
    }
}

#[test]
fn an_addon_hidden_on_this_system_keeps_its_saved_state() {
    use crate::addons::fake::{test_registry_with_linux_only, LINUX_ONLY};
    let section = serde_json::json!({ LINUX_ONLY: { "enabled": false } });
    let (host, _) = AddonHost::for_tests_on_with(test_registry_with_linux_only(), System::Windows, &section);
    let mut written = section.clone();
    host.write_section(&mut written);
    assert_eq!(written[LINUX_ONLY]["enabled"], false, "saved state survives on another system");
}

#[test]
fn requirements_default_to_all_three_systems() {
    assert_eq!(Requirements::default().systems, System::ALL);
    assert_eq!(System::ALL, [System::Windows, System::Linux, System::MacOs]);
}

#[test]
fn the_existing_addons_are_listed_on_all_three_systems() {
    for system in System::ALL {
        let (host, _) = AddonHost::for_tests_on(registry(), system);
        assert_eq!(host.addons().count(), 9, "{system:?}");
        assert_eq!(host.visible(), host.ids(), "{system:?}");
    }
    for entry in registry() {
        if let Entry::Addon(a) = entry {
            assert_eq!(a.requirements().systems, System::ALL, "{}", a.id());
        }
    }
}

#[test]
fn without_a_section_every_addon_is_on() {
    let host = AddonHost::from_section(&serde_json::Value::Null, crate::availability::Availability::this_system());
    assert_eq!(host.visible(), host.ids());
    let host = AddonHost::from_section(&serde_json::json!({}), crate::availability::Availability::this_system());
    assert_eq!(host.visible(), host.ids());
}

#[test]
fn state_is_saved_in_the_section_and_read_back() {
    let mut host = AddonHost::standard();
    host.set_enabled("benchmarks", false);
    let mut section = serde_json::json!({});
    host.write_section(&mut section);
    assert_eq!(section["benchmarks"]["enabled"], serde_json::json!(false));
    assert_eq!(section["drivers"]["enabled"], serde_json::json!(true));

    let again = AddonHost::from_section(&section, crate::availability::Availability::this_system());
    assert!(!again.is_enabled("benchmarks"));
    assert!(again.is_enabled("drivers"));
}

#[test]
fn writing_the_section_keeps_what_it_does_not_own() {
    let mut section = serde_json::json!({
        "drivers": { "enabled": true, "settings": { "sort": "date" } },
        "future-addon": { "enabled": false }
    });
    let mut host = AddonHost::from_section(&section, crate::availability::Availability::this_system());
    host.set_enabled("drivers", false);
    host.write_section(&mut section);
    assert_eq!(section["drivers"]["enabled"], serde_json::json!(false));
    assert_eq!(section["drivers"]["settings"]["sort"], serde_json::json!("date"));
    assert_eq!(section["future-addon"]["enabled"], serde_json::json!(false));
    assert!(section.get("summary").is_none(), "core pages are not saved");
}

#[test]
fn an_addon_reads_and_writes_its_own_settings() {
    let section = json!({ "drivers": { "enabled": true, "settings": { "sort": "date" } } });
    let mut host = AddonHost::from_section(&section, crate::availability::Availability::this_system());
    assert_eq!(host.settings("drivers"), Some(json!({ "sort": "date" })));
    assert_eq!(host.settings("benchmarks"), Some(serde_json::Value::Null));

    assert!(host.set_settings("benchmarks", json!({ "size_mb": 256 })));
    let mut saved = section.clone();
    host.write_section(&mut saved);
    assert_eq!(saved["benchmarks"]["settings"], json!({ "size_mb": 256 }));
    assert_eq!(saved["drivers"]["settings"], json!({ "sort": "date" }));

    let again = AddonHost::from_section(&saved, crate::availability::Availability::this_system());
    assert_eq!(again.settings("benchmarks"), Some(json!({ "size_mb": 256 })));
}

#[derive(serde::Deserialize, Default, PartialEq, Debug)]
#[serde(default)]
struct DriverPrefs {
    sort: String,
    hide_microsoft: bool,
}

#[test]
fn settings_an_addon_cannot_read_fall_back_to_its_defaults_alone() {
    let section = json!({
        "drivers": { "enabled": true, "settings": "garbage" },
        "benchmarks": { "enabled": true, "settings": { "sort": "name", "hide_microsoft": true } }
    });
    let host = AddonHost::from_section(&section, crate::availability::Availability::this_system());
    assert_eq!(read_settings::<DriverPrefs>(&host.settings("drivers").unwrap()), DriverPrefs::default());
    assert_eq!(
        read_settings::<DriverPrefs>(&host.settings("benchmarks").unwrap()),
        DriverPrefs { sort: "name".into(), hide_microsoft: true }
    );
    assert_eq!(read_settings::<DriverPrefs>(&serde_json::Value::Null), DriverPrefs::default());
}

/// An add-on that keeps settings of its own (shared with the test).
struct Prefs(std::sync::Arc<std::sync::Mutex<serde_json::Value>>);

impl Addon for Prefs {
    test_addon!("prefs", "Prefs", "Keeps a unit.");
    fn ui(&mut self, _: &mut egui::Ui, _: &mut PageContext) {}
    fn settings(&self) -> serde_json::Value {
        self.0.lock().unwrap().clone()
    }
    fn load_settings(&mut self, settings: &serde_json::Value) {
        *self.0.lock().unwrap() = settings.clone();
    }
}

#[test]
fn an_addon_gets_its_own_settings_and_what_it_changes_is_saved() {
    let mine = std::sync::Arc::new(std::sync::Mutex::new(serde_json::Value::Null));
    let entries = vec![Entry::Core(Core::Summary), Entry::Addon(Box::new(Prefs(mine.clone())))];
    let section = json!({ "prefs": { "enabled": false, "settings": { "unit": "GB" } } });
    let (mut host, _) = AddonHost::for_tests_with(entries, &section);
    assert_eq!(*mine.lock().unwrap(), json!({ "unit": "GB" }), "handed over at start-up, also while off");
    assert!(!host.sync_settings(), "nothing changed");

    *mine.lock().unwrap() = json!({ "unit": "MB" }); // the user picks another unit
    assert!(host.sync_settings(), "the change is seen, to be saved");
    assert!(!host.sync_settings(), "once");
    assert_eq!(host.settings("prefs"), Some(json!({ "unit": "MB" })));
    let mut saved = section.clone();
    host.write_section(&mut saved);
    assert_eq!(saved["prefs"]["settings"], json!({ "unit": "MB" }));

    host.set_enabled("prefs", true);
    host.set_enabled("prefs", false);
    host.set_enabled("prefs", true);
    assert_eq!(*mine.lock().unwrap(), json!({ "unit": "MB" }), "off and on again, the same settings");
    assert!(host.set_settings("prefs", json!({ "unit": "KB" })));
    assert_eq!(*mine.lock().unwrap(), json!({ "unit": "KB" }), "set through the host, the add-on gets them");
}

#[test]
fn a_corrupt_entry_falls_back_to_defaults_alone_from_and_to_json() {
    use crate::settings::Settings;
    let text = r#"{
        "dark": false,
        "addons": {
            "drivers": "not an object",
            "benchmarks": { "enabled": "yes", "settings": { "size_mb": 64 } },
            "connections": { "enabled": false, "settings": { "resolve": true } }
        }
    }"#;
    let mut s = Settings::from_json(text);
    let host = AddonHost::from_section(&s.addons, crate::availability::Availability::this_system());
    assert!(host.is_enabled("drivers"));
    assert_eq!(host.settings("drivers"), Some(serde_json::Value::Null));
    assert!(host.is_enabled("benchmarks"), "unreadable enabled means on");
    assert_eq!(host.settings("benchmarks"), Some(json!({ "size_mb": 64 })));
    assert!(!host.is_enabled("connections"));
    assert_eq!(host.settings("connections"), Some(json!({ "resolve": true })));

    host.write_section(&mut s.addons);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["dark"], json!(false));
    assert_eq!(saved["addons"]["drivers"], json!({ "enabled": true }));
    assert_eq!(saved["addons"]["connections"], json!({ "enabled": false, "settings": { "resolve": true } }));
}

#[test]
fn unknown_fields_survive_a_read_save_cycle_through_the_host() {
    use crate::settings::Settings;
    let text = r#"{
        "newer_root": [1, 2],
        "addons": {
            "newer_addons_field": "x",
            "drivers": { "enabled": true, "settings": { "sort": "date" }, "newer_entry_field": 3 },
            "not-registered": { "enabled": false, "settings": { "a": 1 } }
        }
    }"#;
    let mut s = Settings::from_json(text);
    let mut host = AddonHost::from_section(&s.addons, crate::availability::Availability::this_system());
    host.set_enabled("disk-space", false);
    host.write_section(&mut s.addons);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["newer_root"], json!([1, 2]));
    assert_eq!(saved["addons"]["newer_addons_field"], json!("x"));
    assert_eq!(saved["addons"]["drivers"]["newer_entry_field"], json!(3));
    assert_eq!(saved["addons"]["drivers"]["settings"], json!({ "sort": "date" }));
    assert_eq!(saved["addons"]["not-registered"], json!({ "enabled": false, "settings": { "a": 1 } }));
}

#[test]
fn turning_an_addon_off_and_on_keeps_its_settings() {
    let section = json!({ "drivers": { "enabled": true, "settings": { "sort": "date" } } });
    let mut host = AddonHost::from_section(&section, crate::availability::Availability::this_system());
    host.set_enabled("drivers", false);
    let mut saved = section.clone();
    host.write_section(&mut saved);
    assert_eq!(saved["drivers"], json!({ "enabled": false, "settings": { "sort": "date" } }));

    let mut host = AddonHost::from_section(&saved, crate::availability::Availability::this_system());
    assert_eq!(host.settings("drivers"), Some(json!({ "sort": "date" })));
    host.set_enabled("drivers", true);
    host.write_section(&mut saved);
    assert_eq!(saved["drivers"], json!({ "enabled": true, "settings": { "sort": "date" } }));
}

#[test]
fn core_pages_and_unknown_ids_have_no_settings() {
    let mut host = AddonHost::standard();
    assert_eq!(host.settings("summary"), None);
    assert_eq!(host.settings("nope"), None);
    assert!(!host.set_settings("summary", json!(1)));
    assert!(!host.set_settings("nope", json!(1)));
}

#[test]
fn a_saved_page_is_found_by_id_or_by_its_old_shown_name() {
    let host = AddonHost::standard();
    assert_eq!(host.resolve_page("drivers"), "drivers");
    assert_eq!(host.resolve_page("system-info"), "system-info");
    assert_eq!(host.resolve_page("Installed Apps"), "installed-apps");
    assert_eq!(host.resolve_page("System Info"), "system-info");
    assert_eq!(host.resolve_page("Colors"), "settings", "Colors is now part of Settings");
    assert_eq!(host.resolve_page("colors"), "settings");
}

#[test]
fn with_italian_active_add_ons_show_italian_names_and_english_names_still_find_their_page() {
    crate::i18n::apply_choice("it");
    let (mut host, _) = AddonHost::for_tests(&json!({ "drivers": { "enabled": false } }));
    let shown: Vec<_> = host.addons().map(|(a, _)| (a.id(), a.name())).filter(|(id, _)| ["disk-space", "installed-apps"].contains(id)).collect();
    let found = ["Disk Space", "Installed Apps", "Spazio su disco"].map(|name| host.resolve_page(name));
    let off = report_parts(host.slots.iter_mut().filter(|s| s.entry.id() == "drivers")).unavailable;
    crate::i18n::apply_choice("");
    assert_eq!(shown, [("installed-apps", "App installate"), ("disk-space", "Spazio su disco")]);
    assert_eq!(found, ["disk-space", "installed-apps", "disk-space"]);
    let reasons: Vec<_> = off.iter().map(|u| u.reason.as_str()).collect();
    assert_eq!(reasons, ["The Drivers add-on is off."], "the system report stays English");
}

#[test]
fn with_italian_active_core_pages_show_italian_names_and_english_names_still_find_their_page() {
    crate::i18n::apply_choice("it");
    let host = AddonHost::standard();
    let names: Vec<_> = host.entries().filter(|(e, _)| matches!(e, Entry::Core(_))).map(|(e, _)| e.name()).take(2).collect();
    let found = ["System Info", "Info di sistema", "Colors"].map(|name| host.resolve_page(name));
    let english = Core::SystemInfo.english_name();
    crate::i18n::apply_choice("");
    assert_eq!(names, ["Riepilogo", "Prestazioni"]);
    assert_eq!(found, ["system-info", "system-info", "settings"]);
    assert_eq!(english, "System Info");
}

#[test]
fn an_unknown_saved_page_gives_summary() {
    let host = AddonHost::standard();
    assert_eq!(host.resolve_page("Nonexistent"), "summary");
    assert_eq!(host.resolve_page(""), "summary");
}

#[test]
fn a_saved_page_whose_addon_is_off_gives_summary() {
    let mut host = AddonHost::standard();
    host.set_enabled("drivers", false);
    assert_eq!(host.resolve_page("drivers"), "summary");
    assert_eq!(host.resolve_page("Drivers"), "summary");
}

#[test]
fn turning_off_the_open_addon_leaves_summary_as_the_open_page() {
    let mut host = AddonHost::standard();
    assert_eq!(host.resolve_page("benchmarks"), "benchmarks");
    host.set_enabled("benchmarks", false);
    assert_eq!(host.resolve_page("benchmarks"), "summary");
    assert_eq!(host.resolve_page("processes"), "processes");
}

#[test]
fn page_flag_opens_the_named_page() {
    let host = AddonHost::standard();
    assert_eq!(host.landing(Some("Power & Freq"), "Last used", "processes"), Landing::Page("power-freq"));
    assert_eq!(host.landing(Some("users"), "Last used", "processes"), Landing::Page("users"));
}

#[test]
fn page_flag_with_an_unknown_page_opens_summary() {
    let host = AddonHost::standard();
    assert_eq!(host.landing(Some("Nope"), "Last used", "processes"), Landing::Page("summary"));
}

#[test]
fn page_flag_on_an_addon_that_is_off_opens_settings_addons_with_it_selected() {
    let mut host = AddonHost::standard();
    host.set_enabled("drivers", false);
    assert_eq!(host.landing(Some("Drivers"), "Last used", "processes"), Landing::AddonSettings(Some("drivers")));
    assert_eq!(host.landing(Some("drivers"), "Last used", "processes"), Landing::AddonSettings(Some("drivers")));
}

#[test]
fn page_flag_add_ons_opens_settings_addons() {
    let host = AddonHost::standard();
    assert_eq!(host.landing(Some("Add-ons"), "Last used", "processes"), Landing::AddonSettings(None));
}

#[test]
fn without_page_flag_the_start_page_or_the_last_page_opens() {
    let mut host = AddonHost::standard();
    assert_eq!(host.landing(None, "Last used", "drivers"), Landing::Page("drivers"));
    assert_eq!(host.landing(None, "Last used", "Disk Space"), Landing::Page("disk-space"));
    assert_eq!(host.landing(None, "services", "drivers"), Landing::Page("services"));
    assert_eq!(host.landing(None, "Services", "drivers"), Landing::Page("services"));
    assert_eq!(host.landing(None, "Gone", "drivers"), Landing::Page("summary"));
    host.set_enabled("drivers", false);
    assert_eq!(host.landing(None, "Last used", "drivers"), Landing::Page("summary"));
    assert_eq!(host.landing(None, "drivers", "processes"), Landing::Page("summary"));
}
