//! Source files stay under 600 lines (#393): a file longer than that is too
//! long to read and change safely. Files that were already longer when the
//! limit arrived are listed in `tests/source_file_length_baseline.txt` with
//! their length then; they may only shrink, and leave the list once under the
//! limit. `scripts/long-files.sh 600 rs` lists the same files.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const LIMIT: usize = 600;
const BASELINE: &str = "tests/source_file_length_baseline.txt";

/// What is wrong with `files` (path → lines) given the `baseline`
/// (path → lines when the limit arrived), one message per problem.
fn check(files: &BTreeMap<String, usize>, baseline: &BTreeMap<String, usize>) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, &lines) in files {
        match baseline.get(path) {
            Some(&before) if lines > before => problems.push(format!(
                "{path} has {lines} lines, more than its {before} in the baseline: it may only shrink"
            )),
            Some(_) if lines <= LIMIT => {
                problems.push(format!("{path} is now {lines} lines, under the limit: remove it from {BASELINE}"))
            }
            None if lines > LIMIT => problems.push(format!(
                "{path} has {lines} lines, over the {LIMIT}-line limit: split it into smaller modules"
            )),
            _ => {}
        }
    }
    for path in baseline.keys().filter(|path| !files.contains_key(*path)) {
        problems.push(format!("{path} no longer exists: remove it from {BASELINE}"));
    }
    problems
}

#[test]
fn a_new_file_over_the_limit_fails() {
    let files = map(&[("src/a.rs", 601), ("src/b.rs", 600)]);
    assert_eq!(
        check(&files, &map(&[])),
        ["src/a.rs has 601 lines, over the 600-line limit: split it into smaller modules"]
    );
}

#[test]
fn a_baselined_file_may_shrink_but_not_grow() {
    let baseline = map(&[("src/a.rs", 900), ("src/b.rs", 900)]);
    let files = map(&[("src/a.rs", 850), ("src/b.rs", 901)]);
    assert_eq!(
        check(&files, &baseline),
        ["src/b.rs has 901 lines, more than its 900 in the baseline: it may only shrink"]
    );
}

#[test]
fn a_baselined_file_under_the_limit_or_gone_is_a_stale_entry() {
    let baseline = map(&[("src/a.rs", 900), ("src/gone.rs", 700)]);
    let files = map(&[("src/a.rs", 600)]);
    assert_eq!(
        check(&files, &baseline),
        [
            format!("src/a.rs is now 600 lines, under the limit: remove it from {BASELINE}"),
            format!("src/gone.rs no longer exists: remove it from {BASELINE}"),
        ]
    );
}

#[test]
fn this_repository_respects_the_limit() {
    let mut files = BTreeMap::new();
    for dir in ["src", "tests"] {
        collect(&Path::new(ROOT).join(dir), &mut files);
    }
    collect(&Path::new(ROOT).join("build.rs"), &mut files);
    let baseline = fs::read_to_string(Path::new(ROOT).join(BASELINE)).unwrap_or_default();
    let baseline = baseline
        .lines()
        .filter_map(|line| {
            let (lines, path) = line.trim().split_once(char::is_whitespace)?;
            Some((path.trim().to_string(), lines.parse().ok()?))
        })
        .collect();
    let problems = check(&files, &baseline);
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
