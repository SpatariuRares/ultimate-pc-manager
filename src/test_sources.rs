//! The crate's source files as the compiler sees them, for tests that read
//! source code (a word no shipped file may contain, a call only one module
//! may make). The module tree is followed from `src/main.rs`; a module
//! declared under `#[cfg(test)]` (or `#[cfg(all(test, …))]`) is test code,
//! and so is everything below it. A test that names files by hand would miss
//! the files a module is later split into.

use std::path::Path;

/// One source file: its path from the crate root with `/`, its text, and
/// whether it is compiled only for tests.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: String,
    pub text: String,
    pub test_only: bool,
}

/// Every source file reachable from the crate roots (`src/main.rs`, and
/// `src/lib.rs`, which Cargo also builds), each module before its children.
pub fn all() -> Vec<Source> {
    static ALL: std::sync::OnceLock<Vec<Source>> = std::sync::OnceLock::new();
    ALL.get_or_init(read_all).clone()
}

fn read_all() -> Vec<Source> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut out = Vec::new();
    for crate_root in ["src/main.rs", "src/lib.rs"] {
        if root.join(crate_root).is_file() {
            visit(&root.join(crate_root), true, false, root, &mut out);
        }
    }
    // A file can be declared twice (`#[path]`): it ships if either does.
    let mut unique: Vec<Source> = Vec::new();
    for source in out {
        match unique.iter_mut().find(|s| s.path == source.path) {
            Some(seen) => seen.test_only &= source.test_only,
            None => unique.push(source),
        }
    }
    unique
}

/// The shipped files of the module whose file is `module` (for example
/// `src/app.rs`): that file and every shipped file below it.
pub fn shipped(module: &str) -> Vec<Source> {
    let below = format!("{}/", module.trim_end_matches(".rs"));
    all().into_iter().filter(|s| !s.test_only && (s.path == module || s.path.starts_with(&below))).collect()
}

/// The source file at `path` alone (for example `src/main.rs`), whether
/// shipped or test-only.
pub fn file(path: &str) -> Source {
    all().into_iter().find(|s| s.path == path).unwrap_or_else(|| panic!("{path} is not a module of the crate"))
}

/// Reads `file`, then every module it declares with `mod name;`. A file that
/// owns its directory (`main.rs`, `mod.rs`, or one loaded with `#[path]`)
/// keeps children beside it; any other `foo.rs` keeps them in `foo/`. Not
/// followed: `mod name;` inside an inline `mod name { … }` (none in this
/// crate; `every_file_under_src_is_reached_from_main` would notice).
fn visit(file: &Path, owns_dir: bool, test_only: bool, root: &Path, out: &mut Vec<Source>) {
    let text = std::fs::read_to_string(file).unwrap_or_else(|e| panic!("read {}: {e}", file.display()));
    let here = file.parent().expect("a file has a folder");
    let children = if owns_dir { here.to_path_buf() } else { here.join(file.file_stem().expect("a file name")) };
    out.push(Source { path: relative(file, root), text: text.clone(), test_only });
    // Attributes seen since the last item, each with its whitespace removed;
    // one may span several lines until its brackets close.
    let mut attributes: Vec<String> = Vec::new();
    let mut open = 0i32;
    for line in text.lines().map(str::trim) {
        if open > 0 || line.starts_with("#[") {
            let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            open += compact.matches('[').count() as i32 - compact.matches(']').count() as i32;
            match attributes.last_mut() {
                Some(last) if !line.starts_with("#[") => last.push_str(&compact),
                _ => attributes.push(compact),
            }
            continue;
        }
        if let Some(name) = declared_module(line) {
            let in_test = test_only || attributes.iter().any(|a| is_test_cfg(a));
            let path_attr = attributes.iter().find_map(|a| a.strip_prefix("#[path=\"").and_then(|p| p.strip_suffix("\"]")));
            let (child, child_owns_dir) = match path_attr {
                Some(p) => (here.join(p), true),
                None if children.join(format!("{name}.rs")).is_file() => (children.join(format!("{name}.rs")), false),
                None => (children.join(name).join("mod.rs"), true),
            };
            visit(&child, child_owns_dir, in_test, root, out);
        }
        if !line.is_empty() && !line.starts_with("//") {
            attributes.clear();
        }
    }
}

/// `name` for a line `mod name;` / `pub mod name;` / `pub(…) mod name;`,
/// `None` for anything else (an inline `mod name { … }` has no file of its own).
fn declared_module(line: &str) -> Option<&str> {
    let mut rest = line.strip_suffix(';')?;
    if let Some(after) = rest.strip_prefix("pub") {
        rest = match after.trim_start().strip_prefix('(') {
            Some(scope) => &scope[scope.find(')')? + 1..],
            None => after,
        }
        .trim_start();
    }
    let name = rest.strip_prefix("mod ")?.trim();
    name.chars().all(|c| c.is_alphanumeric() || c == '_').then_some(name)
}

/// `#[cfg(test)]` or `#[cfg(all(test, …))]`: code that exists only in tests.
/// `#[cfg(any(windows, test))]` also ships, so it is not one.
fn is_test_cfg(compact: &str) -> bool {
    compact == "#[cfg(test)]" || (compact.starts_with("#[cfg(all(") && (compact.contains("(test,") || compact.contains(",test)") || compact.contains(",test,")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_under_src_is_reached_from_main() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut on_disk = Vec::new();
        list_rs(&root.join("src"), root, &mut on_disk);
        let mut reached: Vec<String> = all().into_iter().map(|s| s.path).collect();
        reached.sort();
        on_disk.sort();
        assert_eq!(reached, on_disk);
    }

    #[test]
    fn test_modules_and_everything_below_them_are_test_only() {
        let sources = all();
        let find = |path: &str| sources.iter().find(|s| s.path == path).unwrap_or_else(|| panic!("{path} not reached"));
        assert!(!find("src/main.rs").test_only);
        assert!(!find("src/app.rs").test_only);
        assert!(find("src/test_ui.rs").test_only, "declared #[cfg(test)] in main.rs");
        assert!(find("src/app/tests.rs").test_only);
        assert!(find("src/app/tests/language.rs").test_only, "below a test module, whatever its name");
        assert!(!find("src/addons/drivers/windows.rs").test_only, "cfg(windows) code ships");
        assert!(!find("src/sensors/system_counters/linux/disk.rs").test_only, "reached through #[path]");
    }

    #[test]
    fn declarations_and_attributes_are_read_in_every_spelling() {
        assert_eq!(declared_module("mod a;"), Some("a"));
        assert_eq!(declared_module("pub mod a;"), Some("a"));
        assert_eq!(declared_module("pub(crate) mod a;"), Some("a"));
        assert_eq!(declared_module("pub(in crate::addons) mod a;"), Some("a"));
        assert_eq!(declared_module("mod a {"), None);
        assert_eq!(declared_module("use a::b;"), None);
        assert!(is_test_cfg("#[cfg(test)]"));
        assert!(is_test_cfg("#[cfg(all(test,windows))]"));
        assert!(is_test_cfg("#[cfg(all(not(target_os=\"linux\"),test))]"));
        assert!(!is_test_cfg("#[cfg(any(windows,test))]"));
        assert!(!is_test_cfg("#[cfg(not(test))]"));
    }

    #[test]
    fn shipped_gives_a_module_file_and_its_shipped_children_only() {
        let paths: Vec<String> = shipped("src/widgets.rs").into_iter().map(|s| s.path).collect();
        assert_eq!(paths.first().map(String::as_str), Some("src/widgets.rs"));
        assert!(paths.iter().any(|p| p == "src/widgets/parts.rs"));
        assert!(paths.iter().any(|p| p.starts_with("src/widgets/parts/")));
        assert!(paths.iter().all(|p| p == "src/widgets.rs" || p.starts_with("src/widgets/")), "{paths:?}");
        assert!(!paths.iter().any(|p| p.contains("/tests")), "{paths:?}");
    }

    fn list_rs(dir: &Path, root: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                list_rs(&path, root, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(relative(&path, root));
            }
        }
    }
}

fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}
