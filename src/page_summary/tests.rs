//! Tests for `crate::page_summary`.

use super::*;
use crate::sampler::ProcRow;
use crate::theme;
use crate::core_page::testing::{draw, draw_hosted_in, draw_in, Lent};
use crate::perfdata::PerfLive;
use crate::sampler::{NetRow, Snapshot};
use crate::settings::{Settings, SPEEDS};

fn proc(pid: u32, name: &str, user: &str, cpu: f32, mem: u64) -> ProcRow {
    ProcRow { pid, name: name.into(), user: user.into(), cpu, mem, ..Default::default() }
}

fn procs() -> Vec<ProcRow> {
    vec![
        proc(0, "System Idle Process", "", 90.0, 0),
        proc(4, "System", "", 0.4, 0),
        proc(35308, "chrome.exe", "spata", 0.2, 6_000_000_000),
        proc(16244, "Code.exe", "spata", 8.0, 4_300_000_000),
        proc(8944, "explorer.exe", "spata", 0.0, 470_000_000),
    ]
}

/// A sample with Code.exe busy and 2 MB/s on the network.
fn sample() -> Snapshot {
    Snapshot {
        seq: 1,
        cpu_total: 15.4,
        cpu_per_core: vec![20.0, 10.0],
        mem_total: 64 << 30,
        mem_used: 25 << 30,
        perf: PerfLive { cpu_perf_pct: 110.0, ..Default::default() },
        net: vec![NetRow { rx_bps: 1_500_000.0, tx_bps: 500_000.0, total_rx: 9, total_tx: 9 }],
        procs: procs(),
        ..Default::default()
    }
}

fn has(texts: &[String], wanted: &str) -> bool {
    texts.iter().any(|t| t == wanted)
}

#[test]
fn summary_draws_the_verdict_the_rows_and_who_is_using_each_resource_from_a_snapshot() {
    let drawn = draw(&mut SummaryPage::default(), &Settings::default(), &sample());
    for wanted in ["RESOURCES \u{b7} LAST MINUTE", "CPU", "Memory", "Disk", "Network", "15%", "Who is using it", "Code.exe", "8.0%", "chrome.exe", "5.6 GB", "Disk & I/O", "See every process \u{2192}"] {
        assert!(has(&drawn.texts, wanted), "{wanted} is drawn: {:?}", drawn.texts);
    }
    assert!(drawn.actions.is_empty());
}

#[test]
fn the_verdict_chip_names_the_pressure_and_is_left_out_while_nothing_is_judged() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let t = Theme::of(theme::Mode::Dark);
    let cases = [(Some(Pressure::Calm), Some("All good")), (Some(Pressure::Busy), Some("Busy")), (Some(Pressure::Saturated), Some("Under load")), (None, None)];
    for (pressure, chip) in cases {
        let v = Verdict { pressure, headline: "Headline".into(), reason: "Reason".into() };
        let texts = crate::test_ui::texts(&crate::test_ui::run(&ctx, (900.0, 300.0), vec![], |ui| verdict_panel(ui, &t, &v, "Sources")));
        assert!(has(&texts, "Headline") && has(&texts, "Reason") && has(&texts, "Sources"), "{texts:?}");
        for word in ["All good", "Busy", "Under load"] {
            assert_eq!(has(&texts, word), chip == Some(word), "{pressure:?}: {texts:?}");
        }
    }
}

#[test]
fn summary_is_a_page_with_the_standard_header_that_a_sample_reaches_after_the_histories() {
    let page = SummaryPage::default();
    assert_eq!(page.title(), Some("Summary"));
    assert_eq!(page.sample_slot(), SampleSlot::Summary);
}

#[test]
fn a_new_sample_changes_what_summary_draws() {
    let settings = Settings::default();
    let empty = Lent::default();
    let first = sample();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let drawn = draw_in(&ctx, &mut page, &empty.ctx(&settings, &first));
    assert!(has(&drawn.texts, "15%"));
    let second = Snapshot { seq: 2, cpu_total: 99.0, ..sample() };
    let page_ctx = empty.ctx(&settings, &second);
    page.on_sample(&page_ctx);
    let drawn = draw_in(&ctx, &mut page, &page_ctx);
    assert!(has(&drawn.texts, "99%"), "the new sample is drawn: {:?}", drawn.texts);
    assert!(!has(&drawn.texts, "15%"));
}

#[test]
fn switching_to_italian_redraws_the_figures_with_a_decimal_comma_without_a_new_sample() {
    let settings = Settings::default();
    let empty = Lent::default();
    let snap = sample();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let page_ctx = empty.ctx(&settings, &snap);
    page.on_sample(&page_ctx);
    let drawn = draw_in(&ctx, &mut page, &page_ctx);
    assert!(has(&drawn.texts, "8.0%") && has(&drawn.texts, "5.6 GB"), "English first: {:?}", drawn.texts);
    crate::i18n::apply_choice("it");
    let drawn = draw_in(&ctx, &mut page, &page_ctx);
    crate::i18n::apply_choice("");
    for wanted in ["8,0%", "5,6 GB", "25,0 GB / 64,0 GB"] {
        assert!(has(&drawn.texts, wanted), "{wanted} is drawn in Italian: {:?}", drawn.texts);
    }
    assert!(!has(&drawn.texts, "8.0%"));
}

#[test]
fn switching_to_italian_redraws_every_word_of_summary_without_a_new_sample() {
    let settings = Settings::default();
    let empty = Lent::default();
    let snap = sample();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let page_ctx = empty.ctx(&settings, &snap);
    page.on_sample(&page_ctx);
    draw_in(&ctx, &mut page, &page_ctx);
    crate::i18n::apply_choice("it");
    let drawn = draw_in(&ctx, &mut page, &page_ctx);
    let title = page.title();
    crate::i18n::apply_choice("");
    assert_eq!(title, Some("Riepilogo"));
    for wanted in ["RISORSE \u{b7} ULTIMO MINUTO", "DISPOSITIVI", "Memoria", "Disco", "Rete", "Nella norma", "Tutto bene", "Il PC funziona senza problemi", "Chi lo sta usando", "Disco e I/O", "letture e scritture dei processi", "Vedi tutti i processi \u{2192}", "1 scheda di rete", "Package della CPU"] {
        assert!(has(&drawn.texts, wanted), "{wanted} is drawn in Italian: {:?}", drawn.texts);
    }
    for english in ["Who is using it", "Calm", "All good", "Memory", "1 adapter", "See every process \u{2192}"] {
        assert!(!has(&drawn.texts, english), "{english} is left in English: {:?}", drawn.texts);
    }
}

#[test]
fn the_italian_pressure_words_fit_their_column() {
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let t = Theme::of(theme::Mode::Dark);
    crate::i18n::apply_choice("it");
    let mut widths = Vec::new();
    crate::test_ui::run(&ctx, (400.0, 300.0), vec![], |ui| {
        for p in [Pressure::Calm, Pressure::Busy, Pressure::Saturated] {
            widths.push((p.word(), ui.painter().layout_no_wrap(p.word().to_string(), t.fonts.row.clone(), egui::Color32::WHITE).size().x));
        }
    });
    crate::i18n::apply_choice("");
    for (word, width) in widths {
        assert!(width <= WORD_W, "{word} is {width} px wide");
    }
}

#[test]
fn the_verdict_names_the_resource_in_italian_with_its_own_article() {
    crate::i18n::apply_choice("it");
    let disk = Card { metric: Metric::Disk, value: Some("3,0 MB/s".into()), pressure: Some(Pressure::Saturated), ..Default::default() };
    let busiest = [Consumers { metric: Metric::Disk, top: vec![crate::summary_view::Consumer { pid: 1, name: "a.exe".into(), figure: "3,0 MB/s".into(), share: 1.0 }] }];
    let v = crate::summary_view::verdict(false, &[&disk], &busiest, "");
    crate::i18n::apply_choice("");
    assert_eq!(v.headline, "Il PC è sotto carico: il disco è saturo");
    assert_eq!(v.reason, "La maggior parte dell'attività del disco va a a.exe (3,0 MB/s)");
}

#[test]
fn summary_rebuilds_when_the_network_units_change_without_a_new_sample() {
    let mut settings = Settings::default();
    settings.bits_per_second = true;
    let empty = Lent::default();
    let snap = sample();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let before = draw_in(&ctx, &mut page, &empty.ctx(&settings, &snap));
    assert!(has(&before.texts, "16.0 Mbps"), "{:?}", before.texts);
    settings.bits_per_second = false;
    let after = draw_in(&ctx, &mut page, &empty.ctx(&settings, &snap));
    assert!(has(&after.texts, "1.9 MB/s"), "{:?}", after.texts);
    assert!(!has(&after.texts, "16.0 Mbps"));
}

#[test]
fn paused_summary_says_so() {
    let mut settings = Settings::default();
    settings.speed = SPEEDS.iter().position(|s| s.1 == 0).expect("a Paused speed");
    let drawn = draw(&mut SummaryPage::default(), &settings, &sample());
    assert!(has(&drawn.texts, "Updates paused"), "{:?}", drawn.texts);
}

#[test]
fn a_custom_cpu_colour_reaches_summary() {
    let (settings, cpu) = crate::test_ui::custom_cpu();
    let snap = Snapshot::default();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    let empty = Lent::default();
    let page_ctx = empty.ctx(&settings, &snap);
    let out = crate::test_ui::run(&ctx, (1200.0, 800.0), vec![], |ui| page.draw(ui, &page_ctx, &mut Vec::new()));
    assert!(crate::test_ui::colours(&out).contains(&cpu));
}

/// The test add-on host: a made-up CPU, no real sensor.
fn host() -> crate::addons::AddonHost {
    crate::addons::AddonHost::for_tests(&serde_json::json!({})).0
}

#[test]
fn summary_holds_the_sensors_only_while_it_is_drawn() {
    let (settings, snap, empty) = (Settings::default(), sample(), Lent::default());
    let mut addons = host();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons);
    crate::addons::until("the sensors run", || addons.context().sensors().threads() > 0);
    addons.end_frame();
    draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons); // still drawn: kept
    addons.end_frame();
    assert!(addons.context().sensors().threads() > 0, "still drawn: kept");
    addons.end_frame(); // another page: Summary did not ask
    crate::addons::until("the sensors stop", || addons.context().sensors().threads() == 0);
}

#[test]
fn summary_fills_its_sensor_tiles_from_the_sensors_while_it_is_drawn() {
    let (settings, snap, empty) = (Settings::default(), sample(), Lent::default());
    let mut addons = host();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    crate::addons::until("a sensor frame reaches the tiles", || {
        draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons);
        page.has_frame()
    });
}

#[test]
fn dropping_the_frame_when_summary_leaves_means_coming_back_never_shows_it() {
    let (settings, snap, empty) = (Settings::default(), sample(), Lent::default());
    let mut addons = host();
    let mut page = SummaryPage::default();
    let ctx = crate::test_ui::context(theme::Mode::Dark);
    crate::addons::until("a sensor frame reaches the tiles", || {
        draw_hosted_in(&ctx, &mut page, &empty.ctx(&settings, &snap), &mut addons);
        page.has_frame()
    });
    page.drop_frame();
    assert!(!page.has_frame(), "the old frame is gone");
}

#[test]
fn the_summary_band_sums_up_cpu_speed_memory_and_processes() {
    assert_eq!(summary_sub(15.42, 4900, 40.5, 389), "CPU 15.4% at 4.90 GHz \u{b7} memory 40.5% \u{b7} 389 processes");
    assert_eq!(summary_sub(0.0, 0, 0.0, 1), "CPU 0.0% \u{b7} memory 0.0% \u{b7} 1 process", "no speed reading: no speed");
}

