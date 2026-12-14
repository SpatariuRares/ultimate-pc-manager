//! The Processes page in Italian: its header, toolbar, columns, strip,
//! statuses, menu and questions.

use super::*;

#[test]
fn in_italian_the_processes_page_draws_its_header_toolbar_columns_and_strip_in_italian() {
    let texts = in_italian(|| processes_texts(&mut Shown::headless(Settings::default(), loaded())));
    for shown in [
        "Processi", "Vista processi", "Filtra per nome, utente o PID", "Esporta in CSV", "Aggiornamento", "Pausa", "Normale — 1/s", "In esecuzione ora",
        "processi", "Processore", "Più attivi ora", "Colonne 17 di 20",
    ] {
        assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
    }
    for heading in ["Nome", "Stato", "Utente", "Memoria", "Lettura disco", "Scrittura disco", "Priorità", "Comando"] {
        assert!(texts.iter().any(|t| is_heading(t, heading)), "a {heading} heading in {texts:?}");
    }
    for english in ["Export to CSV", "Update speed", "Running now", "Busiest now", "Process View", "settings.general.speeds.normal"] {
        assert!(!texts.iter().any(|t| t == english), "{english} left in {texts:?}");
    }
}

#[test]
fn in_italian_a_rows_status_and_priority_read_italian() {
    let mut snap = loaded();
    snap.procs = vec![ProcRow { status: "Suspended".into(), priority: "Above normal", ..proc(21, "busy.exe", "spata", 2.0, 1_000_000) }];
    let texts = in_italian(|| processes_texts(&mut Shown::headless(Settings::default(), snap)));
    for shown in ["Sospeso", "Sopra il normale"] {
        assert!(texts.iter().any(|t| t == shown), "{shown} in {texts:?}");
    }
}

#[test]
fn in_italian_the_process_menu_and_its_submenus_read_italian() {
    let p = ProcRow { status: "Suspended".into(), ..proc(7, "Code.exe", "spata", 0.0, 0) };
    crate::i18n::apply_choice("it");
    let view = process_view_items(&Settings::default());
    let entries = menu_entries(&p, &[&p], &no_view_state(&view));
    let many = menu_entries(&p, &[&p, &p], &no_view_state(&view));
    crate::i18n::apply_choice("");
    let names = labels(&entries);
    for item in ["Ispeziona", "Termina attività", "Forza chiusura", "Termina albero processi", "Sospendi", "Imposta priorità", "Visualizza", "Copia nome processo"] {
        assert!(names.contains(&item), "{item} in {names:?}");
    }
    assert!(menu_item(&entries, "Riprendi").0, "a suspended process can be resumed whatever the language");
    assert_eq!(labels(submenu(&entries, "Imposta priorità")), ["Tempo reale", "Alta", "Sopra il normale", "Normale", "Sotto il normale", "Bassa"]);
    assert_eq!(labels(submenu(&entries, "Visualizza"))[0], "Albero dei processi");
    assert_eq!(labels(submenu(&entries, "Valori risorse")), ["Valori", "Percentuali"]);
    assert!(labels(&many).contains(&"Termina attività selezionate"), "{:?}", labels(&many));
}

#[test]
fn in_italian_the_end_questions_read_italian() {
    let (title, question, note) = in_italian(|| {
        let many = EndAsk::before(&Action::EndMany { pids: vec![1, 2], force: false, tree: false }).expect("a question");
        (many.title(), many.question(), many.note())
    });
    assert_eq!(
        (title, question.as_str(), note),
        ("Termina attività selezionate", "Terminare 2 processi selezionati?", "I dati non salvati di questi processi potrebbero andare persi.")
    );
}

#[test]
fn in_italian_the_header_toolbar_and_headings_fit_without_overlapping_at_the_default_window_size() {
    // The page's room in the default window (1335 x 812) beside the
    // navigation.
    let out = in_italian(|| {
        let mut app = Shown::headless(Settings::default(), loaded());
        let ctx = crate::test_ui::context(theme::Mode::Dark);
        crate::test_ui::run(&ctx, (1335.0 - 240.0, 812.0), vec![], |ui| app.page_processes(ui, &mut Vec::new()))
    });
    // The header, toolbar, strip and column headings: what is drawn
    // down to the headings' row.
    let all = all_text_spots(&out);
    let headings = all.iter().find(|(t, _)| is_heading(t, "Nome")).expect("a Nome heading").1;
    let spots: Vec<_> = all.into_iter().filter(|(_, r)| r.top() <= headings.bottom()).collect();
    for (i, (a, ra)) in spots.iter().enumerate() {
        for (b, rb) in &spots[i + 1..] {
            assert!(!ra.shrink(0.5).intersects(rb.shrink(0.5)), "{a:?} {ra:?} overlaps {b:?} {rb:?}");
        }
    }
}
