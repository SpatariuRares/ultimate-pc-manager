//! Source files stay under 600 lines (#393, #405): a file longer than that
//! is too long to read and change safely. `scripts/long-files.sh 600 rs`
//! lists the same files.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const LIMIT: usize = 600;

/// One message per file of `files` (path → lines) over the limit.
fn check(files: &BTreeMap<String, usize>) -> Vec<String> {
    files
        .iter()
        .filter(|&(_, &lines)| lines > LIMIT)
        .map(|(path, lines)| format!("{path} has {lines} lines, over the {LIMIT}-line limit: split it into smaller modules"))
        .collect()
}

#[test]
fn a_file_over_the_limit_fails_and_one_at_the_limit_passes() {
    let files = map(&[("src/a.rs", 601), ("src/b.rs", 600)]);
    assert_eq!(check(&files), ["src/a.rs has 601 lines, over the 600-line limit: split it into smaller modules"]);
}

#[test]
fn this_repository_respects_the_limit() {
    let mut files = BTreeMap::new();
    for dir in ["src", "tests"] {
        collect(&Path::new(ROOT).join(dir), &mut files);
    }
    collect(&Path::new(ROOT).join("build.rs"), &mut files);
    assert!(files.len() > 100, "the sources were found");
    let problems = check(&files);
    assert!(problems.is_empty(), "\n{}\n", problems.join("\n"));
}

/// Every `.rs` file under `path`, keyed by its path from the repository root
/// with `/` separators, with its line count as `wc -l` gives it.
fn collect(path: &Path, files: &mut BTreeMap<String, usize>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            collect(&entry.unwrap().path(), files);
        }
    } else if path.extension().is_some_and(|ext| ext == "rs") {
        let relative = path.strip_prefix(ROOT).unwrap();
        let key = relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        let lines = fs::read(path).unwrap().iter().filter(|&&b| b == b'\n').count();
        files.insert(key, lines);
    }
}

fn map(entries: &[(&str, usize)]) -> BTreeMap<String, usize> {
    entries.iter().map(|&(path, lines)| (path.to_string(), lines)).collect()
}
