//! docs/options.md and the help text name the same options.
//!
//! The help text is written by hand (`USAGE` in `src/main.rs`) and so is the page; this test
//! fails when one names an option that the other does not. The help of a build without the
//! feature `flac-encode` leaves `--compression` and `--no-tags` out, so those options are
//! expected in the help only with that feature.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The options that only a build with `flac-encode` shows in its help.
const FLAC_ONLY: [&str; 2] = ["--compression", "--no-tags"];

/// Every `--name` in `text` (two dashes, then lower-case letters and dashes).
fn long_options(text: &str) -> BTreeSet<String> {
    let bytes = text.as_bytes();
    let mut found = BTreeSet::new();
    let mut i = 0;
    while i + 2 < bytes.len() {
        let starts = bytes[i] == b'-' && bytes[i + 1] == b'-' && bytes[i + 2].is_ascii_lowercase();
        let boundary = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'-');
        if starts && boundary {
            let mut end = i + 2;
            while end < bytes.len() && (bytes[end].is_ascii_lowercase() || bytes[end] == b'-') {
                end += 1;
            }
            found.insert(text[i..end].trim_end_matches('-').to_string());
            i = end;
        } else {
            i += 1;
        }
    }
    found
}

/// The options of the page: the first cell of each row of the table under `## Options`.
fn page_options(page: &str) -> BTreeSet<String> {
    let mut on = false;
    let mut found = BTreeSet::new();
    for line in page.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            on = heading == "Options";
            continue;
        }
        if on && line.starts_with("| `") {
            let cell = line.split('|').nth(1).unwrap_or("");
            found.extend(long_options(cell));
        }
    }
    found
}

#[test]
fn options_page_and_help_name_the_same_options() {
    let docs_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    if !docs_dir.is_dir() {
        // The packaged crate has no docs/ folder: the comparison runs in the repository.
        eprintln!("docs/ is not here: not compared");
        return;
    }
    let page_path = docs_dir.join("options.md");
    let page = std::fs::read_to_string(&page_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", page_path.display()));
    let help = Command::new(env!("CARGO_BIN_EXE_dsd2pcm"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();

    let in_page = page_options(&page);
    assert!(
        in_page.len() >= 10,
        "the options table was not found in docs/options.md: {in_page:?}"
    );
    let mut in_help = long_options(&help);
    let mut expected = in_page.clone();
    // The help text does not name the option that prints it.
    assert!(expected.remove("--help"), "docs/options.md has no --help");
    in_help.remove("--help");
    // `--features` is cargo's option, in the sentence on how to build with FLAC output.
    in_help.remove("--features");
    if !cfg!(feature = "flac-encode") {
        for name in FLAC_ONLY {
            assert!(in_page.contains(name), "docs/options.md has no {name}");
            expected.remove(name);
            in_help.remove(name);
        }
    }
    let only_page: Vec<_> = expected.difference(&in_help).collect();
    let only_help: Vec<_> = in_help.difference(&expected).collect();
    assert!(
        only_page.is_empty(),
        "in docs/options.md but not in --help: {only_page:?}"
    );
    assert!(
        only_help.is_empty(),
        "in --help but not in docs/options.md: {only_help:?}"
    );

    // The synopsis of the page names the same options as its table.
    let synopsis: String = page
        .lines()
        .skip_while(|l| *l != "## Synopsis")
        .take_while(|l| *l != "## Options")
        .collect::<Vec<_>>()
        .join("\n");
    let in_synopsis = long_options(&synopsis);
    for name in &in_page {
        if name != "--help" && name != "--version" {
            assert!(
                in_synopsis.contains(name),
                "the synopsis of docs/options.md has no {name}"
            );
        }
    }
}
