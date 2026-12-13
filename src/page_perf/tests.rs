//! The Performance page's tests.

use super::*;

use crate::core_page::testing::{draw, draw_as};

fn shows(texts: &[String], word: &str) -> bool {
    texts.iter().any(|t| t == word)
}

/// One frame of `page` in `ctx` with the given Performance history.
fn frame_with(ctx: &egui::Context, page: &mut PerformancePage, settings: &Settings, snap: &Snapshot, ph: &PerfHistory, events: Vec<egui::Event>) -> (Vec<String>, Vec<Action>, egui::FullOutput) {
    let lent = crate::core_page::testing::Lent::default();
    let mut pc = lent.ctx(settings, snap);
    pc.histories.perf = ph;
    let mut actions = Vec::new();
    let out = crate::test_ui::run(ctx, (1400.0, 900.0), events, |ui| page.draw(ui, &pc, &mut actions));
    (crate::test_ui::texts(&out), actions, out)
}

/// The events of a click on the first text `word` drawn in `out`.
fn click_on(out: &egui::FullOutput, word: &str) -> Vec<egui::Event> {
    let at = crate::test_ui::flat_shapes(out)
        .into_iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == word => Some(t.pos + vec2(6.0, 6.0)),
            _ => None,
        })
        .expect("the word is drawn");
    click_at(at)
}

/// A click at `at`.
fn click_at(at: egui::Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    vec![egui::Event::PointerMoved(at), button(true), button(false)]
}

#[test]
fn the_whole_device_tab_is_one_target_its_icon_and_its_line_under_the_name_included() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
    let mut page = PerformancePage::default();
    let (_, _, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    let name = crate::test_ui::flat_shapes(&first)
        .into_iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "Memory" => Some(t.pos),
            _ => None,
        })
        .expect("the Memory tab");
    // Left of the name: the colour dot and the icon; under it, its figures.
    for at in [name + vec2(-24.0, 8.0), name + vec2(10.0, 24.0)] {
        let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_at(at));
        assert_eq!(actions, [Action::PerfSetting(PerfSetting::Device("memory".into()))], "a click at {at:?}");
        frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    }
}

#[test]
fn it_draws_the_device_list_and_the_cpu_from_a_snapshot_without_the_app() {
    let drawn = draw(&mut PerformancePage::default(), &Settings::default(), &Snapshot::default());
    for word in ["Performance", "CPU", "Memory", "Network", "% Utilization by logical processor"] {
        assert!(shows(&drawn.texts, word), "{word} is drawn");
    }
    assert!(!shows(&drawn.texts, tr("performance.graphs.hardFaults")), "the CPU is the device shown, not Memory");
    assert!(drawn.actions.is_empty(), "drawing alone asks for nothing");
}

/// The "Pressure:" value of `item` for a snapshot, if the page shows one.
fn pressure_of(item: PerfItem, perf: crate::perfdata::PerfLive) -> Option<String> {
    let app = TaskApp::headless(crate::settings::Settings::default(), Snapshot { seq: 1, perf, ..Default::default() });
    app.stats(item).table.into_iter().find(|(k, _)| k == "Pressure:").map(|(_, v)| v)
}

#[test]
fn the_cpu_memory_and_disk_panels_show_the_pressure_the_kernel_reports() {
    let perf = crate::perfdata::PerfLive { cpu_pressure: Some(3.2), memory_pressure: Some(0.5), io_pressure: Some(12.0), ..Default::default() };
    assert_eq!(pressure_of(PerfItem::Cpu, perf.clone()).as_deref(), Some("3.2%"));
    assert_eq!(pressure_of(PerfItem::Memory, perf.clone()).as_deref(), Some("0.5%"));
    assert_eq!(pressure_of(PerfItem::Disk(0), perf).as_deref(), Some("12.0%"));
}

#[test]
fn a_kernel_without_pressure_leaves_the_panels_as_they_were() {
    for item in [PerfItem::Cpu, PerfItem::Memory, PerfItem::Disk(0)] {
        assert_eq!(pressure_of(item, Default::default()), None, "{item:?}: no row, not a blank one");
    }
}

#[test]
fn a_value_too_long_for_its_row_goes_whole_under_its_label() {
    let long = "Linux CPU frequency scaling (cpufreq), a value much longer than the column";
    let st = Stats { groups: vec![("Power", vec![("Frequency driver".into(), long.into())])], ..Default::default() };
    let ctx = crate::test_ui::context(Mode::Dark);
    let out = crate::test_ui::run(&ctx, (300.0, 400.0), vec![], |ui| stat_groups(ui, &st));
    let texts = crate::test_ui::texts(&out);
    assert!(shows(&texts, "Frequency driver"), "{texts:?}");
    assert!(texts.concat().contains(long), "the whole value, wrapped: {texts:?}");
}

#[test]
fn unavailable_machine_facts_show_the_unavailable_wording_and_no_blank_facts() {
    let facts = ["Sockets", "Physical cores", "Base speed", "L1 cache", "Virtual machine"];
    let here = Availability::this_system();
    let on_this_system = draw_as(&mut PerformancePage::default(), &Settings::default(), &Snapshot::default(), here).texts;
    assert_eq!(shows(&on_this_system, "Sockets"), here.is_available(SystemFacility::MachineInformation), "{on_this_system:?}");
    let without_facts = Availability::everything_without(&[SystemFacility::MachineInformation]);
    let drawn = draw_as(&mut PerformancePage::default(), &Settings::default(), &Snapshot::default(), without_facts);
    assert!(shows(&drawn.texts, "Not available on this system."), "{:?}", drawn.texts);
    assert!(shows(&drawn.texts, "Performance") && shows(&drawn.texts, "CPU"), "the page stays: {:?}", drawn.texts);
    for fact in facts {
        assert!(!shows(&drawn.texts, fact), "{fact} is left out: {:?}", drawn.texts);
    }
}

#[test]
fn it_opens_on_the_device_saved_in_the_settings() {
    let mut settings = Settings::default();
    settings.perf_device = "memory".into();
    let drawn = draw(&mut PerformancePage::default(), &settings, &Snapshot::default());
    assert!(shows(&drawn.texts, tr("performance.graphs.hardFaults")), "Memory is shown");
    assert!(!shows(&drawn.texts, "% Utilization by logical processor"), "not the CPU");
}

#[test]
fn a_click_on_a_device_shows_it_and_asks_the_app_to_save_the_choice() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
    let mut page = PerformancePage::default();
    let (_, _, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&first, "Memory"));
    assert_eq!(actions, [Action::PerfSetting(PerfSetting::Device("memory".into()))]);
    let (texts, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    assert!(shows(&texts, tr("performance.graphs.hardFaults")), "Memory stays shown with the saved setting not yet applied");
    assert!(actions.is_empty());
}

#[test]
fn a_device_missing_for_a_moment_shows_the_cpu_and_keeps_the_saved_choice() {
    let mut settings = Settings::default();
    settings.perf_device = "power".into();
    let mut page = PerformancePage::default();
    let drawn = draw(&mut page, &settings, &Snapshot::default());
    assert!(shows(&drawn.texts, "% Utilization by logical processor"), "the CPU meanwhile");
    let mut live = Snapshot::default();
    live.perf.cpu_power_w = Some(12.5);
    let drawn = draw(&mut page, &settings, &live);
    assert!(shows(&drawn.texts, "CPU package power"), "the saved device once it exists");
}

#[test]
fn the_cpu_graph_checkboxes_ask_for_the_settings_they_change_through_actions() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
    let mut page = PerformancePage::default();
    let (texts, actions, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    assert!(shows(&texts, "Logical processors") && shows(&texts, "Show kernel times"), "{texts:?}");
    assert!(actions.is_empty());
    let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&first, "Logical processors"));
    assert_eq!(actions, [Action::PerfSetting(PerfSetting::Logical(false))]);
    let (_, _, next) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&next, "Show kernel times"));
    assert_eq!(actions, [Action::PerfSetting(PerfSetting::Kernel(false))]);
}

#[test]
fn the_heat_map_has_one_row_per_logical_processor_and_only_with_logical_processors_on() {
    let snap = Snapshot { cpu_per_core: vec![10.0, 90.0, 40.0], ..Default::default() };
    let ph: PerfHistory = (0..3).map(|i| (format!("core{i}"), (0..80).map(|j| (j % 100) as f32).collect::<VecDeque<f32>>())).collect();
    let ctx = crate::test_ui::context(Mode::Dark);
    let (texts, _, _) = frame_with(&ctx, &mut PerformancePage::default(), &Settings::default(), &snap, &ph, vec![]);
    for row in ["CPU 0", "CPU 1", "CPU 2"] {
        assert!(shows(&texts, row), "{row}: {texts:?}");
    }
    let mut overall = Settings::default();
    overall.perf_logical = false;
    let (texts, _, _) = frame_with(&ctx, &mut PerformancePage::default(), &overall, &snap, &ph, vec![]);
    assert!(!shows(&texts, "CPU 0") && !shows(&texts, "% Utilization by logical processor"), "{texts:?}");
}

#[test]
fn the_cpu_figures_are_grouped_now_chip_power_and_system_without_colons() {
    let app = TaskApp::headless(Settings::default(), Snapshot { seq: 1, cpu_per_core: vec![1.0; 4], ..Default::default() });
    let st = app.stats(PerfItem::Cpu);
    let names: Vec<&str> = st.groups.iter().filter(|(_, rows)| !rows.is_empty()).map(|(n, _)| *n).collect();
    assert_eq!(names, ["Now", "Chip", "Power", "System"]);
    let group_of = |label: &str| st.groups.iter().find(|(_, rows)| rows.iter().any(|(k, _)| k == label)).map(|(n, _)| *n);
    assert_eq!(group_of("Utilization"), Some("Now"));
    assert_eq!(group_of("Logical processors"), Some("Chip"));
    assert_eq!(group_of("Virtual machine"), Some("System"), "the table's \"Virtual machine:\" without its colon");
    assert_eq!(st.groups.iter().map(|(_, r)| r.len()).sum::<usize>(), st.top.len() + st.table.len(), "every figure in one group");
}

#[test]
fn refresh_is_asked_of_the_app() {
    let ctx = crate::test_ui::context(Mode::Dark);
    let (settings, snap, ph) = (Settings::default(), Snapshot::default(), PerfHistory::new());
    let mut page = PerformancePage::default();
    let (_, _, first) = frame_with(&ctx, &mut page, &settings, &snap, &ph, vec![]);
    let (_, actions, _) = frame_with(&ctx, &mut page, &settings, &snap, &ph, click_on(&first, "      Refresh"));
    assert_eq!(actions, [Action::Refresh]);
}

#[test]
fn the_graph_draws_the_history_the_app_lends() {
    let (settings, snap) = (Settings::default(), Snapshot::default());
    let ctx = crate::test_ui::context(Mode::Dark);
    let shapes = |ph: &PerfHistory| {
        let (_, _, out) = frame_with(&ctx, &mut PerformancePage::default(), &settings, &snap, ph, vec![]);
        crate::test_ui::flat_shapes(&out).len()
    };
    let ph: PerfHistory = [("cpu".to_string(), (0..60).map(|i| (i % 50) as f32).collect::<VecDeque<f32>>())].into();
    assert!(shapes(&ph) > shapes(&PerfHistory::new()), "a history adds a line to the graph");
}

#[test]
fn a_custom_cpu_colour_reaches_performance() {
    let (settings, cpu) = crate::test_ui::custom_cpu();
    let snap = Snapshot::default();
    assert_eq!(devices(&settings, &snap, machine_of(&snap, None), &PerfHistory::new(), Availability::everything())[0].color, cpu, "the CPU tile");
    let ctx = crate::test_ui::context(Mode::Dark);
    let (_, _, out) = frame_with(&ctx, &mut PerformancePage::default(), &settings, &snap, &PerfHistory::new(), vec![]);
    let drawn = crate::test_ui::colours(&out);
    assert!(drawn.contains(&cpu), "the CPU graph");
    assert!(!drawn.contains(&theme::GRAPHS.cpu), "no default CPU colour left");
}

/// Performance's "Speed" for a sample at `perf_pct`% of a `base_mhz`
/// base clock, with sysinfo reporting 2.90 GHz, and Summary's view of it.
fn speeds(base_mhz: u32, perf_pct: f32) -> (String, crate::summary_view::SummaryView) {
    let snap = Snapshot { seq: 1, cpu_freq_mhz: 2_900, perf: crate::perfdata::PerfLive { cpu_perf_pct: perf_pct, ..Default::default() }, ..Default::default() };
    let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
    app.machine_info = Some(crate::summary_view::tests::clocked(base_mhz));
    app.rebuild_summary();
    let stats = app.stats(PerfItem::Cpu);
    let speed = stats.top.iter().find(|(k, _)| k == "Speed").map(|(_, v)| v.clone()).expect("a Speed figure");
    (speed, app.summary_view().clone())
}

#[test]
fn the_cpu_speed_is_the_base_clock_times_the_performance_level_and_blank_when_either_is_unknown() {
    assert_eq!(speeds(3_400, 110.0).0, "3.74 GHz", "base clock x performance level");
    assert_eq!(speeds(3_400, 0.0).0, "\u{2014}", "no performance level: blank, by the one shared rule");
    assert_eq!(speeds(0, 110.0).0, "\u{2014}", "no base clock: blank, by the one shared rule");
}

/// The CPU panel's figures and table of a 10-core Apple M4 snapshot (4
/// performance and 6 efficiency cores), as the macOS facts give it.
fn apple_m4_stats() -> (Figures, Figures) {
    apple_m4_stats_as(Availability::everything())
}

/// A panel's figures or table: `(name, value)` lines.
type Figures = Vec<(String, String)>;

/// The same on a system with only the facilities `availability` has.
fn apple_m4_stats_as(availability: Availability) -> (Figures, Figures) {
    let snap = Snapshot { seq: 1, cpu_per_core: vec![5.0; 10], ..Default::default() };
    let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
    app.availability = availability;
    let cpu = crate::perfdata::CpuInfo { sockets: 1, cores: 10, performance_cores: 4, efficiency_cores: 6, l1: 1_966_080, l2: 20 << 20, ..Default::default() };
    app.machine_info = Some(crate::perfdata::StaticInfo { cpu, ..Default::default() });
    let stats = app.stats(PerfItem::Cpu);
    (stats.top, stats.table)
}

/// The Memory panel's figures of a Mac with LPDDR5 memory whose
/// modules say nothing else.
fn mac_memory_top() -> Vec<(String, String)> {
    mac_memory_top_as(Availability::everything())
}

/// The same on a system with only the facilities `availability` has.
fn mac_memory_top_as(availability: Availability) -> Vec<(String, String)> {
    let mut app = TaskApp::headless(crate::settings::Settings::default(), Snapshot { seq: 1, ..Default::default() });
    app.availability = availability;
    let mem = crate::perfdata::MemInfo { kind: Some("LPDDR5"), ..Default::default() };
    app.machine_info = Some(crate::perfdata::StaticInfo { mem, ..Default::default() });
    app.stats(PerfItem::Memory).top
}

#[test]
fn without_the_firmware_details_the_rows_they_fill_are_left_out_not_dashed() {
    let without_firmware = Availability::everything_without(&[SystemFacility::FirmwareDetails]);
    let (_, table) = apple_m4_stats_as(without_firmware);
    assert!(!table.iter().any(|(k, _)| k == "Fast Startup:"), "{table:?}");
    let top = mac_memory_top_as(without_firmware);
    for gone in ["Speed", "Slots used", "Form factor"] {
        assert!(!top.iter().any(|(k, _)| k == gone), "{gone} is left out: {top:?}");
    }
    assert!(top.iter().any(|(k, v)| k == "Type" && v == "LPDDR5"), "the type the profile names stays: {top:?}");
    assert!(!top.iter().any(|(_, v)| v == "\u{2014}"), "no dash: {top:?}");
}

#[test]
fn without_handle_counts_the_cpu_panel_has_no_handles_row() {
    let (_, table) = apple_m4_stats();
    assert!(table.iter().any(|(k, _)| k == crate::i18n::t(words::HANDLES)), "kept where the system counts handles: {table:?}");
    let (_, table) = apple_m4_stats_as(Availability::everything_without(&[SystemFacility::ProcessHandleCounts]));
    assert!(!table.iter().any(|(k, _)| k == crate::i18n::t(words::HANDLES)), "{table:?}");
}

#[test]
fn with_the_firmware_details_an_unknown_one_is_still_a_dash() {
    let (_, table) = apple_m4_stats();
    assert!(table.iter().any(|(k, v)| k == "Fast Startup:" && v == "\u{2014}"), "{table:?}");
    let top = mac_memory_top();
    assert!(top.iter().any(|(k, v)| k == "Slots used" && v == "\u{2014}"), "{top:?}");
}

#[test]
fn a_hybrid_mac_shows_its_performance_and_efficiency_cores() {
    let (_, table) = apple_m4_stats();
    let row = |k: &str| table.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    assert_eq!(row("Performance cores:").as_deref(), Some("4"));
    assert_eq!(row("Efficiency cores:").as_deref(), Some("6"));
    assert_eq!(row("Physical cores:").as_deref(), Some("10"));
    assert_eq!(row("Logical processors:").as_deref(), Some("10"));
}

#[test]
fn a_processor_that_is_not_hybrid_shows_no_core_type_rows() {
    let snap = Snapshot { seq: 1, cpu_per_core: vec![5.0; 4], ..Default::default() };
    let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
    app.machine_info = Some(crate::perfdata::StaticInfo { cpu: crate::perfdata::CpuInfo { cores: 4, ..Default::default() }, ..Default::default() });
    let table = app.stats(PerfItem::Cpu).table;
    assert!(!table.iter().any(|(k, _)| k == "Performance cores:" || k == "Efficiency cores:"), "{table:?}");
}

#[test]
fn without_the_processor_clocks_the_speed_figures_are_left_out_not_dashed() {
    let (top, table) = apple_m4_stats_as(Availability::everything_without(&[SystemFacility::CpuClocks]));
    assert!(!top.iter().any(|(k, _)| k == "Speed"), "{top:?}");
    for gone in ["Base speed:", "Frequency driver:", "Frequency governor:", "Power preference:"] {
        assert!(!table.iter().any(|(k, _)| k == gone), "{gone} is left out: {table:?}");
    }
    assert!(top.iter().any(|(k, _)| k == "Utilization"), "the rest stays");
}

#[test]
fn summary_shows_the_cpu_speed_performance_shows() {
    let (performance, summary) = speeds(3_400, 110.0);
    assert_eq!(summary.cpu.sub_text(), performance);
}

/// Power & Freq's "Core Average" (Hz) for a CPU read at `perf_pct`% of a
/// `base_mhz` base clock, as the page's frame carries it.
fn core_average_speed_hz(base_mhz: u32, perf_pct: f32) -> Option<f64> {
    let sample = crate::sensors::cpu::CpuSample {
        base_mhz: Some(base_mhz as f64),
        performance_percent: Some(perf_pct as f64),
        ..Default::default()
    };
    let frame = crate::sensors::model::Frame::build(1, &[sample.readings(std::time::Instant::now(), crate::availability::Availability::everything())], Vec::new());
    frame.reading(crate::sensors::cpu::CORE_AVERAGE).and_then(|r| r.value)
}
/// The same inputs through the app: one fake processor provider, read
/// by the sampler for the core pages and by a page for the sensors.
/// Returns Performance's "Speed", Summary's view and the sensor
/// pipeline's "Core Average" (Hz).
fn speeds_through_the_app(base_mhz: u32, perf_pct: f32) -> (String, crate::summary_view::SummaryView, Option<f64>) {
    use crate::sensors::{fake, service::ProviderGroup, SensorService};
    let sample = crate::sensors::cpu::CpuSample { base_mhz: Some(base_mhz as f64), performance_percent: Some(perf_pct as f64), ..Default::default() };
    let service = SensorService::grouped(vec![(ProviderGroup::Counters, fake::provider("Windows counters", &fake::Script::cpu(sample)))]);
    let mut app = TaskApp::headless_over(crate::settings::Settings::default(), service.clone(), |snap: &mut Snapshot| snap.cpu_freq_mhz = 2_900);
    app.machine_info = Some(crate::summary_view::tests::clocked(base_mhz));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.snap.seq == 0 {
        app.pull_samples();
        assert!(std::time::Instant::now() < end, "no sample");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.rebuild_summary();
    let speed = app.stats(PerfItem::Cpu).top.iter().find(|(k, _)| k == "Speed").map(|(_, v)| v.clone()).expect("a Speed figure");
    let page = service.interest();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let frame = loop {
        if let Some(frame) = page.latest() {
            break frame;
        }
        assert!(std::time::Instant::now() < end, "no sensor frame");
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let hz = frame.reading(crate::sensors::cpu::CORE_AVERAGE).and_then(|r| r.value);
    (speed, app.summary_view().clone(), hz)
}

#[test]
fn summary_performance_and_the_core_average_give_the_same_speed_for_the_same_inputs() {
    let (performance, summary, hz) = speeds_through_the_app(3_400, 110.0);
    let hz = hz.expect("a Core Average");
    assert_eq!(crate::metrics::fmt_ghz((hz / 1e6) as f32), performance);
    assert_eq!(summary.cpu.sub_text(), performance);
    assert_eq!(performance, "3.74 GHz");
}
#[test]
fn the_speed_is_blank_on_summary_and_the_core_average_when_an_input_is_unknown() {
    for (base, pct) in [(3_400, 0.0), (0, 110.0)] {
        assert_eq!(speeds(base, pct).1.cpu.sub_text(), "\u{2014}", "Summary at {base} MHz x {pct}%");
        assert_eq!(speeds(base, pct).0, "\u{2014}", "Performance at {base} MHz x {pct}%");
        assert_eq!(core_average_speed_hz(base, pct), None,"Power & Freq at {base} MHz x {pct}%");
    }
}
#[test]
fn with_italian_active_performance_writes_a_decimal_comma_and_switching_back_needs_no_restart() {
    let snap = Snapshot {
        seq: 1,
        cpu_total: 15.4,
        cpu_per_core: vec![20.0, 10.0],
        mem_total: 64 << 30,
        mem_used: 25 << 30,
        perf: crate::perfdata::PerfLive { cpu_perf_pct: 110.0, ..Default::default() },
        ..Default::default()
    };
    let mut app = TaskApp::headless(crate::settings::Settings::default(), snap);
    app.machine_info = Some(crate::summary_view::tests::clocked(3_400));
    let top = |app: &TaskApp, item: PerfItem, key: &str| app.stats(item).top.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_default();
    let sidebar = |app: &TaskApp| devices(&app.settings, &app.snap, app.machine(), &app.ph, app.availability).into_iter().map(|d| (d.line1, d.line2)).collect::<Vec<_>>();
    crate::i18n::apply_choice("it");
    assert_eq!(top(&app, PerfItem::Cpu, tr("performance.stats.utilization")), "15,4%");
    assert_eq!(top(&app, PerfItem::Cpu, tr("performance.stats.speed")), "3,74 GHz");
    assert_eq!(top(&app, PerfItem::Memory, tr("performance.stats.inUse")), "25,0 GB");
    assert_eq!(sidebar(&app)[1], ("25,0 GB / 64,0 GB".to_string(), "39,1%".to_string()));
    crate::i18n::apply_choice("");
    assert_eq!(top(&app, PerfItem::Cpu, tr("performance.stats.utilization")), "15.4%", "back in English on the next frame");
    assert_eq!(sidebar(&app)[1], ("25.0 GB / 64.0 GB".to_string(), "39.1%".to_string()));
}

/// Performance's combined Network device for `net`.
fn network_device(net: Vec<crate::sampler::NetRow>) -> Dev {
    let mut app = TaskApp::headless(crate::settings::Settings::default(), Snapshot { seq: 1, net, ..Default::default() });
    app.settings.bits_per_second = false;
    devices(&app.settings, &app.snap, app.machine(), &app.ph, app.availability).into_iter().find(|d| d.item == PerfItem::Network).expect("a Network device")
}

#[test]
fn performance_network_device_is_unchanged_by_the_shared_combining() {
    use crate::sampler::NetRow;
    let both = network_device(vec![
        NetRow { rx_bps: 1024.0, tx_bps: 2048.0, total_rx: 10, total_tx: 0 },
        NetRow { rx_bps: 1024.0, tx_bps: 0.0, total_rx: 0, total_tx: 5 },
        NetRow { ..Default::default() },
    ]);
    assert_eq!(both.line1, "2 network interfaces", "adapters that carried bytes");
    let two_kb = fmt_bytes_rate(2048.0);
    assert_eq!(both.line2, format!("S: {two_kb}  R: {two_kb}"), "sent and received summed over every adapter");
    assert_eq!(network_device(vec![]).line1, "1 network interface", "never fewer than one, as before");
}

/// The texts of one frame of the device `key` at the app's default
/// window size (less the sidebar), with the pairs of texts that overlap
/// and the texts that go past the page's right edge.
fn at_default_size(key: &str) -> (Vec<String>, Vec<String>) {
    use crate::perfdata::{DiskInfo, GpuInfo, StaticInfo};
    let machine = StaticInfo {
        disks: vec![DiskInfo { number: 0, model: "Samsung SSD 990 PRO 2TB".into(), letters: vec!['C'], ..Default::default() }],
        gpus: vec![GpuInfo { luid: 7, name: "NVIDIA GeForce RTX 4070".into(), ..Default::default() }],
        ..Default::default()
    };
    let snap = Snapshot { seq: 1, cpu_per_core: vec![10.0; 8], machine: Some(std::sync::Arc::new(machine)), ..Default::default() };
    let mut settings = Settings::default();
    settings.perf_device = key.into();
    settings.perf_logical = true;
    let ctx = crate::test_ui::context(Mode::Dark);
    let lent = crate::core_page::testing::Lent::default();
    let ph = PerfHistory::new();
    let mut pc = lent.ctx(&settings, &snap);
    pc.histories.perf = &ph;
    let width = 1335.0 - 240.0;
    let out = crate::test_ui::run(&ctx, (width, 812.0), vec![], |ui| PerformancePage::default().draw(ui, &pc, &mut Vec::new()));
    let rects: Vec<(String, Rect)> = crate::test_ui::flat_shapes(&out)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if !t.galley.text().trim().is_empty() => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
            _ => None,
        })
        .collect();
    let mut wrong = Vec::new();
    for (i, (a, ra)) in rects.iter().enumerate() {
        if ra.right() > width + 0.5 {
            wrong.push(format!("{a:?} goes past the right edge"));
        }
        for (b, rb) in &rects[i + 1..] {
            if ra.shrink(1.0).intersects(rb.shrink(1.0)) {
                wrong.push(format!("{a:?} overlaps {b:?}"));
            }
        }
    }
    (crate::test_ui::texts(&out), wrong)
}

#[test]
fn with_italian_active_the_performance_page_speaks_italian() {
    crate::i18n::apply_choice("it");
    let (cpu, _) = at_default_size("cpu");
    let (memory, _) = at_default_size("memory");
    let (gpu, _) = at_default_size("gpu:7");
    crate::i18n::apply_choice("");
    for wanted in ["Prestazioni", "Memoria", "Rete", "% Utilizzo", "Mostra tempi del kernel", "Processori logici", "Adesso", "Socket", "Utilizzo"] {
        assert!(shows(&cpu, wanted), "{wanted} on the CPU panel: {cpu:?}");
    }
    assert!(!shows(&cpu, "Show kernel times") && !shows(&cpu, "Now"), "{cpu:?}");
    for wanted in ["In uso", "Disponibile", "Utilizzo memoria"] {
        assert!(shows(&memory, wanted), "{wanted} on the Memory panel: {memory:?}");
    }
    for wanted in ["Motori", "Complessivo", "Memoria GPU dedicata", "Scheda video"] {
        assert!(shows(&gpu, wanted), "{wanted} on the GPU panel: {gpu:?}");
    }
}

#[test]
fn in_italian_no_performance_label_overlaps_another_or_leaves_the_page_at_the_default_size() {
    crate::i18n::apply_choice("it");
    let checked: Vec<(&str, Vec<String>)> = ["cpu", "memory", "disk:0", "network", "gpu:7"].into_iter().map(|k| (k, at_default_size(k).1)).collect();
    crate::i18n::apply_choice("");
    for (key, wrong) in checked {
        assert!(wrong.is_empty(), "{key}: {wrong:?}");
    }
}

#[test]
fn with_italian_active_the_figures_are_named_and_grouped_in_italian() {
    let app = TaskApp::headless(Settings::default(), Snapshot { seq: 1, cpu_per_core: vec![1.0; 4], ..Default::default() });
    crate::i18n::apply_choice("it");
    let st = app.stats(PerfItem::Cpu);
    let net = app.stats(PerfItem::Network);
    crate::i18n::apply_choice("");
    let names: Vec<&str> = st.groups.iter().filter(|(_, rows)| !rows.is_empty()).map(|(n, _)| *n).collect();
    assert_eq!(names, ["Adesso", "Chip", "Alimentazione", "Sistema"]);
    assert!(st.table.iter().any(|(k, _)| k == "Processori logici:"), "{:?}", st.table);
    assert!(net.top.iter().any(|(k, v)| k == "Nome interfaccia" && v == "Tutte le interfacce"), "{:?}", net.top);
}
