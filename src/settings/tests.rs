//! Tests for `crate::settings`.

use super::*;
use serde_json::json;

#[test]
fn unknown_root_fields_survive_a_read_save_cycle() {
    let text = r#"{ "dark": false, "from_a_newer_version": { "x": 1 }, "addons": {} }"#;
    let s = Settings::from_json(text);
    assert!(!s.dark);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["from_a_newer_version"], json!({ "x": 1 }));
    assert_eq!(saved["dark"], json!(false));
}

#[test]
fn a_bad_global_field_does_not_erase_the_addons_or_unknown_fields() {
    let text = r#"{ "speed": "fast", "kept": 7,
            "addons": { "drivers": { "enabled": false, "settings": { "sort": "date" } } } }"#;
    let s = Settings::from_json(text);
    assert_eq!(s.speed, Settings::default().speed);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["addons"]["drivers"], json!({ "enabled": false, "settings": { "sort": "date" } }));
    assert_eq!(saved["kept"], json!(7));
}

#[test]
fn the_language_choice_is_saved_and_starts_on_the_system() {
    assert_eq!(Settings::default().language, "", "a fresh install follows the system");
    let s = Settings::from_json(r#"{ "language": "it" }"#);
    assert_eq!(s.language, "it");
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["language"], json!("it"));
}

#[test]
fn the_minimized_process_list_rate_is_saved_and_an_old_file_gets_5_s() {
    assert_eq!(Settings::from_json(r#"{ "dark": false }"#).minimized_process_ms(), 5_000, "a file from before the setting");
    let s = Settings::from_json(r#"{ "minimized_process_list": 3 }"#);
    assert_eq!(s.minimized_process_ms(), 60_000);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["minimized_process_list"], json!(3));
    assert_eq!(Settings::from_json(r#"{ "minimized_process_list": 0 }"#).minimized_process_ms(), 0, "at the update speed");
    assert_eq!(Settings::from_json(r#"{ "minimized_process_list": 9 }"#).minimized_process_ms(), 5_000, "an unknown choice falls back to 5 s");
}

#[test]
fn the_process_tree_setting_is_saved_and_starts_on() {
    assert!(Settings::default().process_tree, "a fresh install shows the tree");
    let s = Settings::from_json(r#"{ "process_tree": false }"#);
    assert!(!s.process_tree);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["process_tree"], json!(false));
    assert!(Settings::from_json(r#"{ "process_tree": "yes" }"#).process_tree, "a bad value falls back to on");
}

#[test]
fn the_two_process_hiding_settings_start_off_and_are_saved() {
    let d = Settings::default();
    assert!(!d.show_self_in_reports && !d.hide_microsoft);
    let s = Settings::from_json(r#"{ "show_self_in_reports": true, "hide_microsoft": true }"#);
    assert!(s.show_self_in_reports && s.hide_microsoft);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!((saved["show_self_in_reports"].clone(), saved["hide_microsoft"].clone()), (json!(true), json!(true)));
    assert!(!Settings::from_json(r#"{ "hide_microsoft": 3 }"#).hide_microsoft, "a bad value falls back to off");
}

#[test]
fn answer_ai_clients_starts_off_and_is_saved() {
    assert!(!Settings::default().answer_ai_clients, "nothing is exposed until the user turns it on");
    let s = Settings::from_json(r#"{ "answer_ai_clients": true }"#);
    assert!(s.answer_ai_clients);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["answer_ai_clients"], json!(true));
    assert!(!Settings::from_json(r#"{ "process_tree": false }"#).answer_ai_clients, "an older file gets it off");
}

#[test]
fn ask_before_applying_efficiency_mode_starts_on_and_is_saved() {
    assert!(Settings::default().ask_efficiency, "a fresh install asks first");
    let s = Settings::from_json(r#"{ "ask_efficiency": false }"#);
    assert!(!s.ask_efficiency);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["ask_efficiency"], json!(false));
    assert!(Settings::from_json(r#"{ "process_tree": false }"#).ask_efficiency, "an older file gets it on");
}

#[test]
fn the_show_exited_processes_setting_is_saved_and_starts_on() {
    assert!(Settings::default().show_exited, "a fresh install keeps exited processes a moment");
    let s = Settings::from_json(r#"{ "show_exited": false }"#);
    assert!(!s.show_exited);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["show_exited"], json!(false));
    assert!(Settings::from_json(r#"{ "process_tree": false }"#).show_exited, "an older file gets it on");
}

#[test]
fn the_smooth_cpu_readings_setting_is_saved_and_starts_off() {
    assert!(!Settings::default().smooth_cpu, "a fresh install shows the last reading");
    let s = Settings::from_json(r#"{ "smooth_cpu": true }"#);
    assert!(s.smooth_cpu);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["smooth_cpu"], json!(true));
    assert!(!Settings::from_json(r#"{ "process_tree": false }"#).smooth_cpu, "an older file gets it off");
}

#[test]
fn the_highlight_process_updates_setting_is_saved_and_starts_on() {
    assert!(Settings::default().highlight_updates, "a fresh install lights changed rows");
    let s = Settings::from_json(r#"{ "highlight_updates": false }"#);
    assert!(!s.highlight_updates);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["highlight_updates"], json!(false));
    assert!(Settings::from_json(r#"{ "process_tree": false }"#).highlight_updates, "an older file gets it on");
}

#[test]
fn the_resource_values_choice_is_saved_and_starts_on_values() {
    assert!(!Settings::default().process_percents, "a fresh install shows values");
    let s = Settings::from_json(r#"{ "process_percents": true }"#);
    assert!(s.process_percents);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["process_percents"], json!(true));
    assert!(!Settings::from_json(r#"{ "process_tree": false }"#).process_percents, "an older file gets values");
}

#[test]
fn the_inspector_width_survives_a_save_and_older_files_get_the_default() {
    let mut s = Settings::default();
    assert_eq!(s.process_table.inspector_width, INSPECTOR_WIDTH);
    s.process_table.inspector_width = 744.0;
    assert_eq!(Settings::from_json(&s.to_json()).process_table.inspector_width, 744.0);
    let older = Settings::from_json(r#"{ "process_table": { "sort_column": "cpu" } }"#);
    assert_eq!(older.process_table.inspector_width, INSPECTOR_WIDTH);
    assert_eq!(older.process_table.sort_column, "cpu", "the other saved fields are kept");
}

#[test]
fn the_file_activity_width_survives_a_save_and_older_files_get_the_default() {
    let mut s = Settings::default();
    assert_eq!(s.process_table.file_activity_width, FILE_ACTIVITY_WIDTH);
    s.process_table.file_activity_width = 812.0;
    assert_eq!(Settings::from_json(&s.to_json()).process_table.file_activity_width, 812.0);
    let older = Settings::from_json(r#"{ "process_table": { "inspector_width": 700.0 } }"#);
    assert_eq!(older.process_table.file_activity_width, FILE_ACTIVITY_WIDTH);
    assert_eq!(older.process_table.inspector_width, 700.0, "the other saved fields are kept");
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn saved(s: &Settings) -> [String; 5] {
    [hex(s.cpu_color), hex(s.mem_color), hex(s.disk_color), hex(s.net_color), hex(s.accent)]
}

const ORIGINAL: [&str; 5] = ["#7aa2ff", "#f2a65a", "#4fd1c5", "#c99bf5", "#7fd9b0"];

#[test]
fn the_default_graph_colours_are_the_built_in_palette() {
    assert_eq!(saved(&Settings::default()), ORIGINAL);
    let g = crate::theme::Theme::of(crate::theme::Mode::Dark).graphs;
    let d = Settings::default();
    let pairs = [(d.cpu_color, g.cpu), (d.mem_color, g.memory), (d.disk_color, g.disk), (d.net_color, g.network), (d.accent, g.value)];
    for (saved, theme) in pairs {
        assert_eq!(egui::Color32::from_rgb(saved[0], saved[1], saved[2]), theme, "settings and theme agree");
    }
}

#[test]
fn the_old_default_colours_move_to_the_built_in_palette() {
    let text = r#"{ "dark": false, "cpu_color": [17, 125, 187], "mem_color": [139, 18, 174],
            "disk_color": [77, 166, 12], "net_color": [167, 79, 1], "accent": [96, 165, 250] }"#;
    let s = Settings::from_json(text);
    assert_eq!(saved(&s), ORIGINAL);
    assert!(!s.dark, "the other settings stay");
}

#[test]
fn the_bright_palette_saved_by_the_previous_version_moves_to_the_mint_one() {
    let text = r#"{ "cpu_color": [49, 209, 255], "mem_color": [190, 105, 255],
            "disk_color": [54, 211, 102], "net_color": [57, 177, 255], "accent": [83, 190, 250] }"#;
    assert_eq!(saved(&Settings::from_json(text)), ORIGINAL);
}

#[test]
fn a_colour_the_user_chose_is_kept() {
    let text = r#"{ "cpu_color": [200, 10, 10], "mem_color": [139, 18, 174], "accent": [96, 165, 251] }"#;
    let s = Settings::from_json(text);
    assert_eq!(hex(s.cpu_color), "#c80a0a");
    assert_eq!(hex(s.mem_color), "#f2a65a", "an old default next to it still moves");
    assert_eq!(hex(s.accent), "#60a5fb", "one step off the old default is a choice");
}

#[test]
fn an_unreadable_colour_gives_the_original_without_losing_the_others() {
    let text = r#"{ "cpu_color": "blue", "disk_color": [1, 2, 3], "net_color": [167, 79, 1], "speed": 0 }"#;
    let s = Settings::from_json(text);
    assert_eq!(saved(&s), ["#7aa2ff", "#f2a65a", "#010203", "#c99bf5", "#7fd9b0"]);
    assert_eq!(s.speed, 0);
}

#[test]
fn use_original_puts_back_one_colour() {
    let mut s = Settings::from_json(r#"{ "cpu_color": [1, 1, 1], "disk_color": [2, 2, 2] }"#);
    GraphColor::Cpu.use_original(&mut s);
    assert_eq!(hex(s.cpu_color), "#7aa2ff");
    assert_eq!(hex(s.disk_color), "#020202", "the other rows stay");
    assert!(GraphColor::Cpu.is_original(&s));
    assert!(!GraphColor::Disk.is_original(&s));
}

#[test]
fn every_saved_colour_has_one_row() {
    let names: Vec<&str> = GraphColor::ALL.iter().map(|c| c.label()).collect();
    assert_eq!(names, ["CPU", "Memory", "Disk", "Network", "Figures and values"]);
    let originals: Vec<String> = GraphColor::ALL.iter().map(|c| hex(c.original())).collect();
    assert_eq!(originals, ORIGINAL);
}

#[test]
fn text_that_is_not_json_gives_the_defaults() {
    let s = Settings::from_json("{ not json");
    assert_eq!(s.speed, Settings::default().speed);
    assert_eq!(s.addons, json!({}));
}

#[test]
fn a_theme_for_this_run_is_used_but_not_saved() {
    let mut s = Settings::from_json(r#"{ "dark": true }"#);
    s.theme_for_this_run(false);
    assert!(!s.dark, "the run uses the asked theme");
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["dark"], json!(true), "the saved theme is kept");
    s.speed = 0;
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!((saved["dark"].clone(), saved["speed"].clone()), (json!(true), json!(0)), "other changes are saved");
}

#[test]
fn the_theme_pages_draw_with_carries_the_saved_graph_colours() {
    let mut s = Settings { dark: false, ..Settings::default() };
    (s.cpu_color, s.mem_color, s.disk_color, s.net_color, s.accent) = ([1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]);
    let t = s.theme();
    let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
    assert_eq!(t.mode, crate::theme::Mode::Light);
    assert_eq!(
        [rgb(t.graphs.cpu), rgb(t.graphs.memory), rgb(t.graphs.disk), rgb(t.graphs.network), rgb(t.graphs.value)],
        [[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]]
    );
    let original = crate::theme::GRAPHS;
    assert_eq!((t.graphs.gpu, t.graphs.kernel, t.graphs.power), (original.gpu, original.kernel, original.power), "colours the settings don't keep stay");
}

#[test]
fn a_theme_the_user_picks_during_a_theme_run_is_saved() {
    let mut s = Settings::from_json(r#"{ "dark": true }"#);
    s.theme_for_this_run(false);
    s.set_dark(true);
    s.set_dark(false);
    assert!(!s.dark);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["dark"], json!(false), "the user's choice replaces the saved theme");
}

#[test]
fn the_close_button_setting_is_saved_and_starts_on_quit() {
    assert_eq!(Settings::from_json(r#"{ "dark": false }"#).close_button, CloseButton::Quit, "a file from before the setting");
    let s = Settings::from_json(r#"{ "close_button": "minimize" }"#);
    assert_eq!(s.close_button, CloseButton::Minimize);
    let saved: serde_json::Value = serde_json::from_str(&s.to_json()).unwrap();
    assert_eq!(saved["close_button"], json!("minimize"));
    assert_eq!(Settings::from_json(r#"{ "close_button": "tray" }"#).close_button, CloseButton::Quit, "an unknown choice falls back to quit");
}
