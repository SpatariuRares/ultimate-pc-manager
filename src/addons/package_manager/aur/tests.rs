//! The AUR source's tests (Linux only).

use super::super::catalog::Pin;
use super::*;
use crate::fs_root::FsRoot;
use crate::platform::{Launch, When};

fn never() -> AtomicBool {
    AtomicBool::new(false)
}

/// A system whose program folders hold pkexec, pacman and `helpers`
/// (a scratch tree outside the repository, made afresh).
fn system_with(tag: &str, helpers: &[&str]) -> FsRoot {
    let dir = std::env::temp_dir().join(format!("upcm-aur-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("usr/bin")).unwrap();
    for program in ["pkexec", "pacman"].iter().chain(helpers) {
        std::fs::write(dir.join("usr/bin").join(program), "").unwrap();
    }
    FsRoot::at(dir)
}

/// A recording context on a system with `helpers` installed.
fn with_helpers(tag: &str, helpers: &[&str]) -> (AddonContext, std::sync::Arc<crate::platform::RecordingRunner>) {
    let (ctx, runner) = AddonContext::recording();
    (ctx.with_programs(system_with(tag, helpers)), runner)
}

/// The program and arguments of every run, in order, and whether each
/// ran in the fixed locale.
fn runs(runner: &crate::platform::RecordingRunner) -> Vec<(String, Vec<String>, bool)> {
    runner
        .launches()
        .into_iter()
        .map(|l| match l {
            Launch::Run { program, args, untranslated, .. } => (program, args, untranslated),
            other => panic!("expected only runs, got {other:?}"),
        })
        .collect()
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn target<'a>(id: &'a str, log: &'a std::path::Path, pin: &'a Pin) -> Target<'a> {
    Target { catalog: CATALOG, id, log, accept_agreements: true, pin }
}

const YAY_SEARCH: &str = "aur/google-chrome 158.0.8127.107-1 (+2379 7.94) [6d3h] (Installed)\n    The popular web browser by Google (Stable Channel)\n\
aur/lookout-bin 0.2.1-1 (+0 0.00) [9d22h] \n    A fast system monitor\n";

#[test]
fn search_shows_aur_results_marked_with_their_source_through_yay() {
    let (ctx, runner) = with_helpers("search-yay", &["yay"]);
    runner.prepare(When::Arg("-Ssa".into()), 0, YAY_SEARCH);
    let found = Aur.search(&ctx, "-chrome", true, &never()).unwrap().unwrap();
    let rows: Vec<_> = found.iter().map(|f| (f.name.as_str(), f.id.as_str(), f.version.as_str(), f.catalog.as_str(), f.installed, f.origin())).collect();
    assert_eq!(
        rows,
        [
            ("google-chrome", "google-chrome", "158.0.8127.107-1", "aur", true, "aur".to_string()),
            ("lookout-bin", "lookout-bin", "0.2.1-1", "aur", false, "aur".to_string())
        ]
    );
    assert_eq!(runs(&runner), [("/usr/bin/yay".into(), strings(&["-Ssa", "--", "-chrome"]), true)], "the query follows \"--\", in the fixed locale");
}

#[test]
fn paru_is_preferred_and_its_bracketed_installed_mark_is_read() {
    let (ctx, runner) = with_helpers("search-paru", &["paru", "yay"]);
    runner.prepare(When::Arg("-Ssa".into()), 0, "\u{1b}[1maur/\u{1b}[0mparu-bin 2.0.4-1 [+330 ~5.12] [Installed: 2.0.3-1]\n    Feature packed AUR helper\n");
    let found = Aur.search(&ctx, "paru", true, &never()).unwrap().unwrap();
    assert_eq!(found.iter().map(|f| (f.id.as_str(), f.version.as_str(), f.installed)).collect::<Vec<_>>(), [("paru-bin", "2.0.4-1", true)]);
    assert_eq!(runs(&runner)[0].0, "/usr/bin/paru");
}

#[test]
fn a_failing_search_says_why() {
    let (ctx, runner) = with_helpers("search-fails", &["yay"]);
    runner.prepare(When::Arg("-Ssa".into()), 1, "-> error: connection refused\n");
    assert_eq!(Aur.search(&ctx, "x", true, &never()).unwrap(), Err("The search failed (exit code 1). -> error: connection refused".into()));
}

#[test]
fn without_paru_or_yay_the_source_is_absent_and_nothing_fails() {
    let (ctx, runner) = AddonContext::recording();
    assert_eq!(helper(&ctx), None);
    assert_eq!(Aur.search(&ctx, "chrome", true, &never()), Some(Ok(Vec::new())));
    assert_eq!(Aur.list_packages(&ctx, true, &never()), Some(Ok((Vec::new(), 0))));
    assert_eq!(Aur.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
    assert_eq!(Aur.installed_version(&ctx, CATALOG, "google-chrome", true, &never()), Some(None));
    assert!(runs(&runner).is_empty(), "nothing is run without a helper");
    let log = std::env::temp_dir().join("upcm-aur-absent.log");
    assert_eq!(Aur.install(&ctx, &target("google-chrome", &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted(tr(NO_HELPER).into()));
}

#[test]
fn installed_aur_packages_are_pacmans_foreign_ones_with_the_helpers_newer_versions() {
    let (ctx, runner) = with_helpers("list", &["yay"]);
    runner.prepare(When::Arg("-Qm".into()), 0, "google-chrome 158.0.8127.107-1\nlocalsend-bin 1.19.0-3\n");
    runner.prepare(When::Arg("-Qua".into()), 0, "google-chrome 158.0.8127.107-1 -> 159.0.1-1\n");
    let (packages, left_out) = Aur.list_packages(&ctx, true, &never()).unwrap().unwrap();
    assert_eq!(left_out, 0);
    let rows: Vec<_> = packages.iter().map(|p| (p.id.as_str(), p.version.as_str(), p.available.as_str(), p.catalog.as_str())).collect();
    assert_eq!(rows, [("google-chrome", "158.0.8127.107-1", "159.0.1-1", "aur"), ("localsend-bin", "1.19.0-3", "", "aur")]);
    assert_eq!(runs(&runner), [("pacman".into(), strings(&["-Qm"]), true), ("/usr/bin/yay".into(), strings(&["-Qua"]), true)]);
}

#[test]
fn no_foreign_package_is_an_empty_list_not_an_error() {
    let (ctx, runner) = with_helpers("list-none", &["yay"]);
    runner.prepare(When::Arg("-Qm".into()), 1, "");
    assert_eq!(Aur.list_installed(&ctx, true, &never()), Some(Ok(Vec::new())));
}

/// What `-Siia` prints for a package (`deps` and `make` "None" when empty).
fn info(name: &str, base: &str, version: &str, modified: &str, deps: &str, make: &str) -> String {
    format!(
        "Repository                    : aur\nName                          : {name}\nVersion                       : {version}\n\
Depends On                    : {deps}\nMake Deps                     : {make}\nCheck Deps                    : None\n\
Last Modified                 : {modified}\nPackage Base                  : {base}\n"
    )
}

/// Whether any run was a build (`-S` first).
fn built(runner: &crate::platform::RecordingRunner) -> bool {
    runs(runner).iter().any(|(_, args, _)| args.first().map(String::as_str) == Some("-S"))
}

/// Install, update, install again and update again (a bundle listing it
/// twice, "Update all" twice, "Retry the failed ones"): none of them is
/// a confirmation, so nothing is ever built; each says it needs review,
/// with its PKGBUILD by its package base.
#[test]
fn unconfirmed_installs_and_updates_never_build_however_often_they_run() {
    let (ctx, runner) = with_helpers("unconfirmed", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-unconfirmed.log");
    let pin = Pin::default();
    for attempt in 0..4 {
        runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-unconfirmed", "aurtest-base", "1.2-1", "Wed 28 Oct 2026 03:15:22 PM CET", "None", "None"));
        let t = target("aurtest-unconfirmed", &log, &pin);
        let ran = if attempt % 2 == 0 { Aur.install(&ctx, &t, &never(), &mut |_| {}) } else { Aur.update(&ctx, &t, &never(), &mut |_| {}) };
        let Ran::NotStarted(why) = ran else { panic!("attempt {attempt} built: {ran:?}") };
        assert!(why.starts_with("needs review"), "{why}");
        assert!(why.contains("https://aur.archlinux.org/cgit/aur.git/tree/PKGBUILD?h=aurtest-base") && why.contains("PGP keys"), "{why}");
    }
    assert!(!built(&runner), "an unconfirmed package is never built");
    assert_eq!(
        pending_review("aurtest-unconfirmed"),
        Some(Review { name: "aurtest-unconfirmed".into(), version: "1.2-1".into(), last_modified: "Wed 28 Oct 2026 03:15:22 PM CET".into(), base: "aurtest-base".into() })
    );
}

/// Only the explicit confirmation of a package's review builds it: the
/// helper as the user, its pacman steps through pkexec, its sudo loop
/// checked off first.
#[test]
fn only_the_explicit_confirmation_builds_and_never_as_root() {
    let (ctx, runner) = with_helpers("confirmed", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-confirmed.log");
    let pin = Pin::default();
    let text = info("aurtest-confirmed", "aurtest-confirmed", "1.2-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None");
    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    assert!(matches!(Aur.install(&ctx, &target("aurtest-confirmed", &log, &pin), &never(), &mut |_| {}), Ran::NotStarted(_)));
    let review = pending_review("aurtest-confirmed").expect("a review to confirm");
    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    runner.prepare(When::Arg("-Pg".into()), 0, "{\n\t\"sudoflags\": \"\",\n\t\"sudoloop\": false\n}\n");
    runner.prepare(When::Arg("-S".into()), 0, "");
    assert_eq!(confirmed(&review, || Aur.install(&ctx, &target("aurtest-confirmed", &log, &pin), &never(), &mut |_| {})), Ran::Exited(0));
    let all = runs(&runner);
    assert_eq!(all[2], ("/usr/bin/yay".to_string(), strings(&["-Pg"]), true));
    assert_eq!(
        all.last().unwrap(),
        &(
            "/usr/bin/yay".to_string(),
            strings(&["-S", "--aur", "--needed", "--noconfirm", "--answerclean", "None", "--answerdiff", "None", "--answeredit", "None", "--sudo", "/usr/bin/pkexec", "--sudoflags=", "--", "aurtest-confirmed"]),
            false
        )
    );
    assert!(runner.launches().iter().all(|l| matches!(l, Launch::Run { .. })), "nothing runs elevated: the helper calls pkexec itself");
    // Outside the confirmation, the same package is not built again.
    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    assert!(matches!(Aur.update(&ctx, &target("aurtest-confirmed", &log, &pin), &never(), &mut |_| {}), Ran::NotStarted(_)));
    assert_eq!(runs(&runner).iter().filter(|(_, a, _)| a.first().map(String::as_str) == Some("-S")).count(), 1);
}

/// A PKGBUILD changed since it was read (same version, new "Last
/// Modified") needs a new confirmation.
#[test]
fn a_confirmation_is_bound_to_the_version_and_the_last_modified_time() {
    let (ctx, runner) = with_helpers("stale", &["paru"]);
    let log = std::env::temp_dir().join("upcm-aur-stale.log");
    let read = Review { name: "aurtest-stale".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-stale".into() };
    runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-stale", "aurtest-stale", "1.0-1", "Tue 03 Nov 2026 09:00:00 AM CET", "None", "None"));
    let ran = confirmed(&read, || Aur.install(&ctx, &target("aurtest-stale", &log, &Pin::default()), &never(), &mut |_| {}));
    assert!(matches!(&ran, Ran::NotStarted(why) if why.starts_with("needs review")), "{ran:?}");
    assert!(!built(&runner));
    assert_eq!(pending_review("aurtest-stale").map(|r| r.last_modified), Some("Tue 03 Nov 2026 09:00:00 AM CET".into()));
}

/// A dependency only the AUR has, not installed, is never built
/// unreviewed with the package: the build is refused and names it.
#[test]
fn an_aur_only_dependency_not_installed_refuses_the_build_and_names_it() {
    let (ctx, runner) = with_helpers("deps", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-deps.log");
    let text = info("aurtest-deps", "aurtest-deps", "1.0-1", "Mon 02 Nov 2026 10:00:00 AM CET", "git  aurdep-only>=1.0", "go>=1.26");
    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    runner.prepare(When::Arg("-T".into()), 127, "aurdep-only>=1.0\ngo>=1.26\n");
    runner.prepare(When::Arg("aurdep-only".into()), 1, "error: package 'aurdep-only' was not found\n");
    runner.prepare(When::Arg("go".into()), 0, "Repository : extra\nName : go\nVersion : 2:1.26.1-1\n");
    runner.prepare(When::Arg("2:1.26.1-1".into()), 0, "1\n");
    let review = Review { name: "aurtest-deps".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-deps".into() };
    let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-deps", &log, &Pin::default()), &never(), &mut |_| {}));
    assert_eq!(
        ran,
        Ran::NotStarted("it needs these AUR packages, which are not installed: aurdep-only. Install each first through its own AUR install, then this one.".into())
    );
    assert!(!built(&runner));
    assert_eq!(
        runs(&runner)[1..],
        [
            ("pacman".to_string(), strings(&["-T", "--", "git", "aurdep-only>=1.0", "go>=1.26"]), true),
            ("pacman".to_string(), strings(&["-Si", "--", "aurdep-only"]), true),
            ("pacman".to_string(), strings(&["-Si", "--", "go"]), true),
            ("vercmp".to_string(), strings(&["2:1.26.1-1", "1.26"]), true)
        ]
    );
}

/// A dependency whose version bound the repositories can't meet (they
/// have an older one) is not met: nothing is built, and it is named.
#[test]
fn a_dependency_bound_the_repositories_cannot_meet_refuses_the_build_and_names_it() {
    let (ctx, runner) = with_helpers("deps-bound", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-deps-bound.log");
    let text = info("aurtest-bound", "aurtest-bound", "1.0-1", "Mon 02 Nov 2026 10:00:00 AM CET", "foo>=2", "None");
    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    runner.prepare(When::Arg("-T".into()), 127, "foo>=2\n");
    runner.prepare(When::Arg("foo".into()), 0, "Repository      : extra\nName            : foo\nVersion         : 1.4-1\n");
    runner.prepare(When::Arg("1.4-1".into()), 0, "-1\n");
    let review = Review { name: "aurtest-bound".into(), version: "1.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-bound".into() };
    let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-bound", &log, &Pin::default()), &never(), &mut |_| {}));
    assert_eq!(ran, Ran::NotStarted("its dependency \u{201c}foo>=2\u{201d} is not met: the repositories have foo 1.4-1.".into()));
    assert!(!built(&runner));
    assert_eq!(runs(&runner).last(), Some(&("vercmp".to_string(), strings(&["1.4-1", "2"]), true)));
}

/// paru adds its configured SudoFlags to pkexec's: with some set, the
/// build is refused; without, paru builds with its sudo loop off.
#[test]
fn paru_refuses_with_sudoflags_configured_and_builds_with_its_sudo_loop_off() {
    let (ctx, runner) = with_helpers("paru-config", &["paru"]);
    let log = std::env::temp_dir().join("upcm-aur-paru-config.log");
    let text = info("aurtest-paru", "aurtest-paru", "2.0-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None");
    let review = Review { name: "aurtest-paru".into(), version: "2.0-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-paru".into() };
    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    runner.prepare(When::Arg("-Pg".into()), 0, "[options]\nSudo = sudo\nSudoFlags = -E\nSudoLoop\n");
    let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-paru", &log, &Pin::default()), &never(), &mut |_| {}));
    assert!(matches!(&ran, Ran::NotStarted(why) if why.contains("SudoFlags") && why.contains("paru.conf")), "{ran:?}");
    assert!(!built(&runner));

    runner.prepare(When::Arg("-Siia".into()), 0, &text);
    runner.prepare(When::Arg("-Pg".into()), 0, "[options]\nSudo = sudo\n");
    runner.prepare(When::Arg("-S".into()), 0, "");
    assert_eq!(confirmed(&review, || Aur.install(&ctx, &target("aurtest-paru", &log, &Pin::default()), &never(), &mut |_| {})), Ran::Exited(0));
    assert_eq!(
        runs(&runner).last().unwrap(),
        &("/usr/bin/paru".to_string(), strings(&["-S", "--aur", "--needed", "--skipreview", "--noconfirm", "--nosudoloop", "--sudo", "/usr/bin/pkexec", "--", "aurtest-paru"]), false)
    );
}

/// yay has no flag to turn a configured sudo loop off (it would run
/// `pkexec -v`, which fails): the build is refused while it is on.
#[test]
fn yay_with_its_sudo_loop_on_refuses_the_build() {
    let (ctx, runner) = with_helpers("yay-sudoloop", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-yay-sudoloop.log");
    let review = Review { name: "aurtest-loop".into(), version: "1-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-loop".into() };
    runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-loop", "aurtest-loop", "1-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None"));
    runner.prepare(When::Arg("-Pg".into()), 0, "{\n\t\"sudoflags\": \"\",\n\t\"sudoloop\": true\n}\n");
    let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-loop", &log, &Pin::default()), &never(), &mut |_| {}));
    assert!(matches!(&ran, Ran::NotStarted(why) if why.contains("sudoloop")), "{ran:?}");
    assert!(!built(&runner));
    // On one line, empty or unreadable: refused all the same.
    for config in ["{\"sudoloop\":true}", "", "not json at all"] {
        runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-loop", "aurtest-loop", "1-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None"));
        runner.prepare(When::Arg("-Pg".into()), 0, config);
        runner.prepare(When::Arg("-S".into()), 0, "");
        let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-loop", &log, &Pin::default()), &never(), &mut |_| {}));
        assert!(matches!(ran, Ran::NotStarted(_)), "{config:?}: {ran:?}");
        assert!(!built(&runner), "{config:?}");
    }
}

/// paru's settings empty or not recognisable: the build is refused.
#[test]
fn paru_with_unreadable_settings_refuses_the_build() {
    let (ctx, runner) = with_helpers("paru-unreadable", &["paru"]);
    let log = std::env::temp_dir().join("upcm-aur-paru-unreadable.log");
    let review = Review { name: "aurtest-pu".into(), version: "1-1".into(), last_modified: "Mon 02 Nov 2026 10:00:00 AM CET".into(), base: "aurtest-pu".into() };
    for config in ["", "garbage\n"] {
        runner.prepare(When::Arg("-Siia".into()), 0, &info("aurtest-pu", "aurtest-pu", "1-1", "Mon 02 Nov 2026 10:00:00 AM CET", "None", "None"));
        runner.prepare(When::Arg("-Pg".into()), 0, config);
        runner.prepare(When::Arg("-S".into()), 0, "");
        let ran = confirmed(&review, || Aur.install(&ctx, &target("aurtest-pu", &log, &Pin::default()), &never(), &mut |_| {}));
        assert!(matches!(&ran, Ran::NotStarted(why) if why.contains("paru")), "{config:?}: {ran:?}");
        assert!(!built(&runner), "{config:?}");
    }
}

#[test]
fn helper_settings_and_dependencies_are_read_in_their_own_words() {
    // Fail-closed: only settings read clearly as safe let a build go on.
    let refuses = |kind: HelperKind, config: &str| settings_refusal(kind, config).is_some();
    assert!(!refuses(HelperKind::Yay, "{\n\t\"sudoflags\": \"\",\n\t\"sudoloop\": false\n}\n"));
    assert!(!refuses(HelperKind::Yay, "{\"sudoloop\":false}"));
    for bad in ["{\"sudoloop\":true}", "{\n\t\"sudoloop\": true\n}", "", "garbage \"sudoloop\": false", "{\"sudobin\":\"sudo\"}", "{\"sudoloop\":\"false\"}", "[]"] {
        assert!(refuses(HelperKind::Yay, bad), "yay {bad:?}");
    }
    assert!(!refuses(HelperKind::Paru, "[options]\nSudo = sudo\nSudoLoop\n"));
    assert!(!refuses(HelperKind::Paru, "[options]\nSudoFlags =\n"));
    assert!(!refuses(HelperKind::Paru, "Config {\n    sudo_bin: \"sudo\",\n    sudo_flags: [],\n}\n"));
    for bad in ["SudoFlags = -E\n", "[options]\nSudoFlags = -E\n", "Config {\n    sudo_flags: [\"-E\"],\n}\n", "", "   \n", "garbage", "error: unknown option -g\n"] {
        assert!(refuses(HelperKind::Paru, bad), "paru {bad:?}");
    }
    assert_eq!(dependency_name("go>=1.26"), Some("go"));
    assert_eq!(dependency_name("pacman>6.1"), Some("pacman"));
    assert_eq!(dependency_name("x;rm"), None);
    assert_eq!(parse_helper_version("paru v2.0.4 - libalpm v15.0.0\n").as_deref(), Some("paru 2.0.4"));
}

#[test]
fn the_band_shows_the_aur_through_its_helper_and_version() {
    let (ctx, runner) = with_helpers("version", &["yay"]);
    runner.prepare(When::Arg("--version".into()), 0, "yay v13.1.0 - libalpm v16.0.1\n");
    let r = Aur.availability(&ctx, &never()).unwrap();
    assert_eq!(r, Readiness::AurReady("yay 13.1.0".into()));
    assert_eq!(r.headline(), "AUR through yay 13.1.0 is ready");
    assert!(r.is_ready() && r.repair().is_none());
    assert_eq!(runs(&runner), [("/usr/bin/yay".to_string(), strings(&["--version"]), true)]);
}

#[test]
fn a_package_the_aur_does_not_have_is_not_built() {
    let (ctx, runner) = with_helpers("install-unknown", &["yay"]);
    runner.prepare(When::Nth(0), 1, " -> No AUR package found for nope\n");
    let log = std::env::temp_dir().join("upcm-aur-install-unknown.log");
    assert_eq!(Aur.install(&ctx, &target("nope", &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted("nope is not in the AUR.".into()));
}

#[test]
fn a_name_that_is_not_an_arch_package_name_never_reaches_the_helper() {
    let (ctx, runner) = with_helpers("install-bad", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-install-bad.log");
    for bad in ["--overwrite=*", ".hidden", "Upper", "a b", "x;y", ""] {
        assert!(matches!(Aur.install(&ctx, &target(bad, &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted(_)), "{bad:?}");
        assert!(matches!(Aur.uninstall(&ctx, &target(bad, &log, &Pin::default()), &never(), &mut |_| {}), Ran::NotStarted(_)), "{bad:?}");
    }
    assert!(runs(&runner).is_empty());
    assert!(valid_name("lib32-glibc") && valid_name("c++utils") && valid_name("foo@bar_1.2"));
}

#[test]
fn remove_runs_pacman_as_root_through_pkexec_and_never_takes_dependents() {
    let (ctx, runner) = with_helpers("remove", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-remove.log");
    runner.prepare(When::Nth(0), 0, "Name : localsend-bin\nVersion : 1.19.0-3\nRequired By : None\n");
    runner.prepare(When::Nth(1), 0, "");
    assert_eq!(Aur.uninstall(&ctx, &target("localsend-bin", &log, &Pin::default()), &never(), &mut |_| {}), Ran::Exited(0));
    assert_eq!(
        runs(&runner),
        [
            ("pacman".to_string(), strings(&["-Qi", "--", "localsend-bin"]), true),
            ("/usr/bin/pkexec".to_string(), strings(&["/usr/bin/pacman", "-R", "--noconfirm", "--", "localsend-bin"]), false)
        ]
    );
}

#[test]
fn remove_of_a_package_others_depend_on_changes_nothing_and_names_them() {
    let (ctx, runner) = with_helpers("remove-deps", &["yay"]);
    let log = std::env::temp_dir().join("upcm-aur-remove-deps.log");
    runner.prepare(When::Nth(0), 0, "Name : libfoo\nRequired By : bar  baz\n");
    assert_eq!(
        Aur.uninstall(&ctx, &target("libfoo", &log, &Pin::default()), &never(), &mut |_| {}),
        Ran::NotStarted("other packages depend on it: bar and baz. Nothing was changed.".into())
    );
    assert_eq!(runs(&runner).len(), 1, "only the question ran");
}

#[test]
fn exit_codes_are_classified_and_described() {
    assert_eq!(Aur.classify(0), ExitClass::Installed);
    assert_eq!(Aur.classify(126), ExitClass::Cancelled);
    assert_eq!(Aur.classify(1), ExitClass::Failed);
    assert_eq!(Aur.describe(127), "permission was not granted (exit code 127)");
}
