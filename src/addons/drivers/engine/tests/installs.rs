//! Tests of installing driver updates through the adapter.

use super::*;

#[test]
fn installing_asks_the_adapter_for_every_clicked_offer_and_drops_the_installed_ones() {
    let (hub, runner, adapter) = install_hub();
    hub.lock().updates = offers(&["id-1", "id-2", "id-3"]);
    let before = reads(&adapter);
    adapter.actions.answer_install_updates(installed(&["id-1", "id-2"], "Installed 2 driver updates.", false, false, None));
    hub.install(vec!["id-1".into(), "id-2".into()]);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_install(&["id-1", "id-2"], false)]);
    assert!(runner.launches().is_empty(), "the engine runs no script of its own");
    assert_eq!(hub.lock().message, Some(("Installed 2 driver updates.".to_string(), false)));
    assert_eq!(offer_ids(&hub), ["id-3"], "the installed offers leave the list");
    assert!(!hub.lock().reboot_required);
    crate::addons::until("the list is read again", || reads(&adapter) == before + 1);
}

#[test]
fn an_install_with_a_restore_point_tells_its_note_and_a_needed_restart() {
    let (hub, _, adapter) = install_hub();
    adapter.actions.answer_install_updates(installed(&["id-1"], "Installed 1 driver update.", false, true, Some("Restore point created.")));
    hub.install_with(vec!["id-1".into()], true);
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_install(&["id-1"], true)]);
    let st = hub.lock();
    assert_eq!(st.message, Some(("Restore point created. Installed 1 driver update.".to_string(), false)));
    assert!(st.reboot_required, "the restart the adapter asked for is shown");
    assert!(st.restore_prompt.is_none());
}

#[test]
fn an_install_that_installed_nothing_says_why_and_reads_nothing_again() {
    let (hub, _, adapter) = install_hub();
    hub.lock().updates = offers(&["id-1"]);
    let before = reads(&adapter);
    adapter.actions.answer_install_updates(installed(&[], "Install failed: Windows Update no longer offers the selected updates.", true, false, None));
    hub.install(vec!["id-1".into()]);
    wait_until_idle(&hub);
    assert_eq!(hub.lock().message, Some(("Install failed: Windows Update no longer offers the selected updates.".to_string(), true)));
    assert_eq!(offer_ids(&hub), ["id-1"]);
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert_eq!(reads(&adapter), before, "nothing changed, so no re-read");
}

#[test]
fn an_install_that_could_not_start_a_dismissed_prompt_or_no_such_action_changes_nothing() {
    for (outcome, message) in [
        (Outcome::Failed("PowerShell finished without a result.".into()), ("PowerShell finished without a result.", true)),
        (Outcome::Cancelled(crate::i18n::t(CANCELLED_TEXT).into()), (crate::i18n::t(CANCELLED_TEXT), false)),
        (Outcome::Unsupported, (crate::i18n::t(UNSUPPORTED_TEXT), true)),
    ] {
        let (hub, _, adapter) = install_hub();
        hub.lock().updates = offers(&["id-1"]);
        let before = reads(&adapter);
        adapter.actions.answer_install_updates(outcome.clone());
        hub.install(vec!["id-1".into()]);
        wait_until_idle(&hub);
        let st = hub.lock();
        assert_eq!(st.message, Some((message.0.to_string(), message.1)), "{outcome:?}");
        assert!(!st.reboot_required && st.restore_prompt.is_none(), "{outcome:?}");
        drop(st);
        assert_eq!(offer_ids(&hub), ["id-1"], "{outcome:?}");
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(reads(&adapter), before, "{outcome:?}: nothing changed, so no re-read");
    }
}

#[test]
fn a_refused_restore_point_asks_and_continuing_asks_the_adapter_again_without_one() {
    let (hub, _, adapter) = install_hub();
    let before = reads(&adapter);
    adapter.actions.answer_install_updates(Outcome::RestoreRefused("System Restore is off on drive C:.".into()));
    hub.install_with(vec!["id-1".into()], true);
    wait_until_idle(&hub);
    {
        let st = hub.lock();
        assert_eq!(st.restore_prompt, Some(RestorePrompt { reason: "System Restore is off on drive C:.".into(), redo: Redo::Updates(vec!["id-1".into()]) }));
        assert_eq!(st.message, None, "the change did not run, so no outcome");
    }
    assert_eq!(reads(&adapter), before, "nothing changed, so no re-read");

    adapter.actions.answer_install_updates(installed(&["id-1"], "Installed 1 driver update.", false, false, None));
    hub.continue_without_restore();
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_install(&["id-1"], true), asked_install(&["id-1"], false)]);
    assert!(hub.lock().restore_prompt.is_none());
    assert_eq!(hub.lock().message, Some(("Installed 1 driver update.".to_string(), false)));
}

#[test]
fn cancelling_after_a_refused_restore_point_asks_nothing_more() {
    let (hub, _, adapter) = install_hub();
    adapter.actions.answer_install_updates(Outcome::RestoreRefused("Windows already created a restore point in the last 24 hours.".into()));
    hub.install_with(vec!["id-1".into()], true);
    wait_until_idle(&hub);
    hub.cancel_restore();
    wait_until_idle(&hub);
    assert_eq!(adapter.actions.asked(), [asked_install(&["id-1"], true)], "no second ask");
    let st = hub.lock();
    assert!(st.restore_prompt.is_none());
    assert_eq!(st.message, Some(("Cancelled: nothing was changed.".to_string(), false)));
}
