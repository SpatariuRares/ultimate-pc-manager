//! The translation flow (spec #350): `scripts/translations-status.sh` reports
//! what each language lacks compared with English, and the Claude Code hook
//! `.claude/hooks/require-translations.sh` blocks the release while a language
//! lacks keys. Both are shell scripts that need `jq`, so these tests run on
//! Linux and macOS only.
#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// A throwaway project with the two scripts and the given catalogs.
struct Project(PathBuf);

impl Project {
    fn new(name: &str, catalogs: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!("upm-translation-flow-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, from) in [
            ("scripts/translations-status.sh", "scripts/translations-status.sh"),
            (".claude/hooks/require-translations.sh", ".claude/hooks/require-translations.sh"),
        ] {
            let to = dir.join(path);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::copy(Path::new(ROOT).join(from), &to).unwrap();
        }
        let locales = dir.join("src/i18n/locales");
        fs::create_dir_all(&locales).unwrap();
        for (file, json) in catalogs {
            fs::write(locales.join(file), json).unwrap();
        }
        Project(dir)
    }

    fn status(&self, args: &[&str]) -> Output {
        Command::new("sh")
            .arg("scripts/translations-status.sh")
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }

    fn hook(&self, command: &str) -> Output {
        let input = serde_json_escape(command);
        let mut child = Command::new("sh")
            .arg(self.0.join(".claude/hooks/require-translations.sh"))
            .env("CLAUDE_PROJECT_DIR", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(format!(r#"{{"tool_name":"Bash","tool_input":{{"command":{input}}}}}"#).as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn serde_json_escape(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const EN: &str = r#"{
  "language": { "name": "English" },
  "settings": { "title": "Settings", "rows_one": "{count} row", "rows_other": "{count} rows" }
}"#;
const IT_COMPLETE: &str = r#"{
  "language": { "name": "Italiano" },
  "settings": { "title": "Impostazioni", "rows_one": "{count} riga", "rows_other": "{count} righe" }
}"#;
const IT_PARTIAL: &str = r#"{
  "language": { "name": "Italiano" },
  "settings": { "title": "Impostazioni" }
}"#;
const FR_PARTIAL: &str = r#"{ "language": { "name": "Français" } }"#;

#[test]
fn status_lists_the_missing_keys_of_each_language_and_fails() {
    let project = Project::new("status-missing", &[("en.json", EN), ("it.json", IT_PARTIAL), ("fr.json", FR_PARTIAL)]);
    let out = project.status(&[]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert_eq!(
        text(&out.stdout),
        "Languages missing keys of en.json: fr (3), it (2)\n\
         fr: settings.title, settings.rows_one, settings.rows_other\n\
         it: settings.rows_one, settings.rows_other\n"
    );
}

#[test]
fn status_passes_when_every_language_has_every_english_key() {
    let project = Project::new("status-complete", &[("en.json", EN), ("it.json", IT_COMPLETE)]);
    let out = project.status(&[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "Translations are up to date.\n");
}

#[test]
fn status_json_gives_the_missing_keys_with_their_english_text() {
    let project = Project::new("status-json", &[("en.json", EN), ("it.json", IT_PARTIAL)]);
    let out = project.status(&["--json"]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let compact: String = text(&out.stdout).split_whitespace().collect();
    assert_eq!(compact, r#"{"missingKeys":{"it":{"settings.rows_one":"{count}row","settings.rows_other":"{count}rows"}}}"#);
}

#[test]
fn the_hook_blocks_the_release_commit_while_a_language_lacks_keys() {
    let project = Project::new("hook-commit", &[("en.json", EN), ("it.json", IT_PARTIAL)]);
    let out = project.hook(r#"git commit -m "chore(release): 0.9.0""#);
    assert_eq!(out.status.code(), Some(2));
    let err = text(&out.stderr);
    assert!(err.contains("it (2)"), "{err}");
    assert!(err.contains("translate skill"), "{err}");
}

#[test]
fn the_hook_blocks_pushing_a_version_tag_while_a_language_lacks_keys() {
    let project = Project::new("hook-push", &[("en.json", EN), ("it.json", IT_PARTIAL)]);
    for command in [
        "git push origin v0.9.0",
        "git push origin refs/tags/v0.9.0",
        "git push --tags",
        "git push --follow-tags origin main",
    ] {
        assert_eq!(project.hook(command).status.code(), Some(2), "{command}");
    }
}

#[test]
fn the_hook_lets_other_commands_through_even_with_missing_keys() {
    let project = Project::new("hook-other", &[("en.json", EN), ("it.json", IT_PARTIAL)]);
    for command in [
        "cargo test",
        r#"git commit -m "feat(i18n): translate the settings page""#,
        "git push origin t367",
        "git push origin main",
    ] {
        let out = project.hook(command);
        assert_eq!(out.status.code(), Some(0), "{command}: {}", text(&out.stderr));
    }
}

#[test]
fn the_hook_lets_the_release_through_when_translations_are_complete() {
    let project = Project::new("hook-complete", &[("en.json", EN), ("it.json", IT_COMPLETE)]);
    for command in [r#"git commit -m "chore(release): 0.9.0""#, "git push origin v0.9.0"] {
        let out = project.hook(command);
        assert_eq!(out.status.code(), Some(0), "{command}: {}", text(&out.stderr));
    }
}
