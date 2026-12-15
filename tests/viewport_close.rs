//! Only `src/window_state.rs` sends the window's close request (#364): a
//! close sent elsewhere would follow the close-button setting and could
//! minimize the window where the app means to quit. Quit with
//! `window_state::quit`, or close as X does with `window_state::close_window`.

use std::fs;
use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
/// The one file allowed to send the close request.
const ALLOWED: &str = "src/window_state.rs";

/// The lines of `source` (1-based) that send a raw `ViewportCommand::Close`:
/// a `send_viewport_cmd` call whose arguments, up to its `;`, hold it.
fn raw_closes(source: &str) -> Vec<usize> {
    let mut lines = Vec::new();
    let mut from = 0;
    while let Some(at) = source[from..].find("send_viewport_cmd") {
        let start = from + at;
        let end = source[start..].find(';').map_or(source.len(), |e| start + e);
        if holds_close(&source[start..end]) {
            lines.push(source[..start].matches('\n').count() + 1);
        }
        from = end.max(start + 1);
    }
    lines
}

/// Whether `call` names `ViewportCommand::Close` itself (not `CancelClose`
/// or another command starting with `Close`).
fn holds_close(call: &str) -> bool {
    const CLOSE: &str = "ViewportCommand::Close";
    call.match_indices(CLOSE).any(|(at, _)| {
        call[at + CLOSE.len()..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
    })
}

#[test]
fn a_raw_close_is_found_and_other_commands_are_not() {
    let source = "fn a(ctx: &Context) {\n    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);\n    ctx.send_viewport_cmd(\n        egui::ViewportCommand::Close,\n    );\n    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));\n}\n";
    assert_eq!(raw_closes(source), [3]);
    assert!(raw_closes("assert!(commands.contains(&egui::ViewportCommand::Close));").is_empty());
}

#[test]
fn only_window_state_sends_the_close_request() {
    let mut files = Vec::new();
    collect(&Path::new(ROOT).join("src"), &mut files);
    assert!(files.len() > 100, "the sources were found");
    let problems: Vec<String> = files
        .iter()
        .filter(|(path, _)| path != ALLOWED)
        .flat_map(|(path, source)| raw_closes(source).into_iter().map(move |line| format!("{path}:{line}")))
        .collect();
    assert!(
        problems.is_empty(),
        "\nthese lines send ViewportCommand::Close: quit with window_state::quit, or close as X does with window_state::close_window\n{}\n",
        problems.join("\n")
    );
}

/// Every `.rs` file under `path`, with its path from the repository root
/// (with `/` separators) and its text.
fn collect(path: &Path, files: &mut Vec<(String, String)>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            collect(&entry.unwrap().path(), files);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        let relative = path.strip_prefix(ROOT).unwrap();
        let key = relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        files.push((key, fs::read_to_string(path).unwrap()));
    }
}
