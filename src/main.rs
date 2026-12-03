#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
compile_error!("supported systems: Windows, Linux, macOS");

mod action_elevation;
mod app;
mod app_folders;
mod system;
mod system_info;
mod disks;
mod fs_root;
mod linux_facts;
#[cfg(any(target_os = "macos", test))]
mod mac_facts;
#[cfg(target_os = "macos")]
mod mac_cpu;
#[cfg(target_os = "linux")]
mod proc_fast;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_disks;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_mounts;
#[cfg(target_os = "macos")]
mod mac_disks;
#[cfg(target_os = "macos")]
mod mac_iokit;
// Property lists: the launchd job files (read on macOS, tested everywhere).
#[cfg(any(target_os = "macos", test))]
mod plist;
mod user_sessions;
mod availability;
mod core_page;
mod page_summary;
mod page_colors;
mod page_settings;
mod page_history;
mod page_services;
mod page_startup;
mod page_system;
mod page_users;
mod cpu_topology;
mod addons;
mod file_activity;
mod inspector;
mod list_pages;
mod metrics;
mod page_perf;
mod page_processes;
mod perfdata;
mod path_cache;
mod platform;
mod proc_info;
mod process_menu;
mod process_view;
mod sampler;
mod sensors;
mod settings;
mod summary_view;
mod system_lists;
mod summary_tiles;
mod system_actions;
mod signature;
#[cfg(test)]
mod test_paths;
#[cfg(test)]
mod test_ui;
mod theme;
mod version_info;
mod wait_chain;
mod widgets;
mod file_description;
mod long_path;
mod process_actions;
mod run_open;
mod services;
mod startup_entries;
#[cfg(windows)]
mod win_ffi;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let screenshot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1).cloned());

    settings::move_old_data_folders();
    // This system's availability, built once here and passed to the app,
    // which hands it to the add-on context and the pages.
    let availability = availability::Availability::this_system();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Ultimate PC Manager")
        .with_inner_size([1335.0, 812.0])
        .with_min_inner_size([760.0, 480.0])
        .with_icon(std::sync::Arc::new(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/brand/icon-256.png")).expect("bundled icon"),
        ));
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = &mut options;

    eframe::run_native(
        "Ultimate PC Manager",
        options,
        Box::new(move |cc| Ok(Box::new(app::TaskApp::new(cc, screenshot, availability)))),
    )
}
