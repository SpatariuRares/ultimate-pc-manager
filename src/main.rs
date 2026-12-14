#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
compile_error!("supported systems: Windows, Linux, macOS");

mod action_elevation;
mod app;
mod app_folders;
mod app_history;
mod system;
mod system_info;
mod disks;
mod fs_root;
mod cjk_font;
mod i18n;
mod locale_format;
#[cfg(target_os = "linux")]
mod proc_fast;
// Property lists: the launchd job files (read on macOS, tested everywhere).
#[cfg(any(target_os = "macos", test))]
mod plist;
mod user_sessions;
mod availability;
mod cli;
mod core_page;
mod page_summary;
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
mod mcp;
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
mod test_sources;
#[cfg(test)]
mod test_ui;
mod theme;
mod version_info;
mod wait_chain;
mod widgets;
mod window_state;
mod file_description;
mod long_path;
mod process_actions;
mod process_icons;
mod run_open;
mod scheduled_tasks;
mod services;
mod startup_entries;
#[cfg(windows)]
mod win_ffi;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    // Before any window, folder move or system read.
    match cli::mode(&args) {
        cli::Mode::Help => {
            #[cfg(windows)]
            attach_parent_console();
            print!("{}", cli::HELP);
            return Ok(());
        }
        cli::Mode::Mcp => std::process::exit(mcp_bridge()),
        cli::Mode::App => {}
    }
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

/// `--mcp`: standard input and output forwarded to the running app's MCP
/// endpoint; the exit code is 1 when the app did not answer.
fn mcp_bridge() -> i32 {
    use mcp::endpoint;
    let link = endpoint::address()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no folder for the endpoint"))
        .and_then(|address| endpoint::connect(&address));
    match endpoint::bridge(std::io::stdin(), std::io::stdout(), link) {
        Ok(()) => 0,
        Err(e) => {
            // Standard output carries the protocol; what went wrong goes to
            // standard error, which AI clients show in their logs.
            eprintln!("ultimate-pc-manager --mcp: {e}");
            1
        }
    }
}

/// The release build has no console of its own: `--help` writes to the
/// console it was started from, unless its output is redirected.
#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
    // SAFETY: both calls take plain values; a failure only leaves the
    // output where it was.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
