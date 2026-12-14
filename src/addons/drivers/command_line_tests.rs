//! The Drivers add-on's command-line tests.

use super::*;
use page::Scope;

fn args(a: &[&str]) -> Vec<String> {
    std::iter::once("app.exe").chain(a.iter().copied()).map(String::from).collect()
}

fn opened_with(a: &[&str]) -> (Scope, KernelScope) {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.start(&ctx);
    addon.command_line(&args(a));
    let ui = &addon.page().unwrap().drv_ui;
    (ui.scope, ui.kernel_filter)
}

#[test]
fn a_drivers_scope_opens_kernel_modules_on_that_scope() {
    for scope in KernelScope::ALL {
        assert!(opened_with(&["--page", "Drivers", "--drivers-scope", scope.name()]) == (Scope::Kernel, scope), "{scope:?}");
    }
}

#[test]
fn an_invalid_or_missing_drivers_scope_opens_the_page_as_usual() {
    assert!(opened_with(&["--drivers-scope", "everything"]) == (Scope::Hardware, KernelScope::All));
    assert!(opened_with(&["--page", "Drivers"]) == (Scope::Hardware, KernelScope::All));
}

#[test]
fn a_drivers_scope_alone_opens_the_drivers_page() {
    let (mut host, runner) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": true } }));
    assert_eq!(host.command_line(&args(&["--drivers-scope", "loaded"])).page, Some("drivers"));
    assert_eq!(host.command_line(&args(&[])).page, None);
    assert!(runner.launches().is_empty(), "nothing is launched for it");
}

#[test]
fn a_drivers_scope_is_not_saved_until_the_user_picks_another_one() {
    let (ctx, _) = AddonContext::recording();
    let mut addon = Drivers::default();
    addon.load_settings(&serde_json::json!({ "scope": "builtin" }));
    addon.start(&ctx);
    assert!(addon.command_line(&args(&["--drivers-scope", "loaded"])), "asks for its page");
    assert_eq!(addon.settings(), serde_json::json!({ "scope": "builtin" }), "the saved tab stays");
    addon.stop();
    assert_eq!(addon.settings(), serde_json::json!({ "scope": "builtin" }), "also once off");

    addon.start(&ctx);
    addon.command_line(&args(&["--drivers-scope", "loaded"]));
    addon.page().unwrap().drv_ui.kernel_filter = KernelScope::ThirdParty;
    assert_eq!(addon.settings(), serde_json::json!({ "scope": "kernel", "kernelFilter": "third-party" }), "the user's own pick is saved");
}

#[test]
fn every_name_of_the_page_opens_it_in_any_case() {
    let (host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": true } }));
    for name in ["drivers", "kernel-modules", "modules", "Drivers", "DRIVERS", "Kernel-Modules", "MODULES", "Modules"] {
        assert_eq!(host.landing(Some(name), "Summary", "Summary"), crate::addons::Landing::Page("drivers"), "{name}");
    }
    assert_eq!(host.landing(Some("kernel"), "Summary", "Summary"), crate::addons::Landing::Page(crate::addons::SUMMARY), "other names still fall back");
}

#[test]
fn an_invalid_drivers_scope_is_told_and_leaves_the_saved_scope() {
    let (mut host, _) = crate::addons::AddonHost::for_tests(&serde_json::json!({ "drivers": { "enabled": true, "scope": "builtin" } }));
    let saved = host.settings("drivers");
    assert!(saved.is_some());
    let line = host.command_line(&args(&["--page", "modules", "--drivers-scope", "everything"]));
    assert_eq!(line.errors, vec!["everything (valid scopes: all, loaded, not-loaded, third-party, file-system)".to_string()]);
    assert_eq!(line.page, Some("drivers"), "an invalid value still opens the page");
    assert_eq!(host.settings("drivers"), saved, "the saved scope stays");

    let alone = host.command_line(&args(&["--drivers-scope", "everything"]));
    assert_eq!(alone.page, Some("drivers"), "alone it opens the page on its saved scope");
    assert_eq!(alone.errors.len(), 1);
    assert_eq!(host.settings("drivers"), saved, "the saved scope stays");

    for ok in [&["--drivers-scope", "loaded"][..], &["--drivers-scope=third-party"], &["--page", "Drivers"], &[]] {
        assert!(host.command_line(&args(ok)).errors.is_empty(), "{ok:?}");
    }
}

#[test]
fn a_drivers_scope_while_off_is_ignored() {
    let mut addon = Drivers::default();
    assert!(!addon.command_line(&args(&["--drivers-scope", "loaded"])));
    assert!(addon.page().is_none());
}
