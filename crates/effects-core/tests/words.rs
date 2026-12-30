//! Every text that goes through `tr` has its Turkish, and `tr.json` holds nothing else.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs};

use effects_core::language::TURKISH;

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            if !["target", ".build", "Tests", "tests"]
                .iter()
                .any(|skip| name == *skip)
            {
                sources(&path, found);
            }
        } else if path
            .extension()
            .is_some_and(|kind| ["rs", "swift", "js"].iter().any(|k| kind == *k))
        {
            found.push(path);
        }
    }
}

/// The literals in `tr("…")`, `tr_with("…")` and `word("…")`, but not those of a Rust test module.
fn spoken(source: &str) -> impl Iterator<Item = String> {
    let code = source.split("#[cfg(test)]\nmod tests {").next().unwrap();
    let calls = ["tr(", "tr_with(", "word("].into_iter();
    calls.flat_map(move |call| {
        code.match_indices(call).filter_map(move |(at, _)| {
            let named = code[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            let text = code[at + call.len()..].trim_start().strip_prefix('"')?;
            let mut escaped = false;
            let end = text.find(|c| {
                let ends = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                ends
            })?;
            (!named).then(|| serde_json::from_str(&format!("\"{}\"", &text[..end])).unwrap())
        })
    })
}

fn places(text: &str) -> BTreeSet<&str> {
    let place = |rest: &str| rest.find([':', '}']);
    text.split('{')
        .skip(1)
        .map(|rest| &rest[..place(rest).unwrap()])
        .collect()
}

fn turkish() -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_str(TURKISH).unwrap()
}

#[test]
fn every_text_has_its_turkish_and_nothing_is_left_over() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    sources(&repo.join("crates"), &mut files);
    sources(&repo.join("apps"), &mut files);
    let said: BTreeSet<String> = files
        .iter()
        .flat_map(|file| spoken(&fs::read_to_string(file).unwrap()).collect::<Vec<_>>())
        .collect();
    let known: BTreeSet<String> = turkish().keys().cloned().collect();
    if let Ok(file) = env::var("MISTLE_WORDS") {
        let texts: Vec<_> = said.iter().collect();
        fs::write(file, serde_json::to_string_pretty(&texts).unwrap()).unwrap();
    }
    let missing: Vec<_> = said.difference(&known).collect();
    let unused: Vec<_> = known.difference(&said).collect();
    assert!(missing.is_empty(), "no Turkish for {missing:#?}");
    assert!(unused.is_empty(), "nothing says {unused:#?}");
}

#[test]
fn the_turkish_fills_the_same_places_in_plain_punctuation() {
    let linux = Path::new(env!("CARGO_MANIFEST_DIR")).join("../home-linux/src/tr.json");
    let linux = fs::read_to_string(linux).unwrap();
    let linux: serde_json::Map<_, _> = serde_json::from_str(&linux).unwrap();
    for (english, turkish) in turkish().into_iter().chain(linux) {
        let turkish = turkish.as_str().unwrap();
        assert_eq!(places(turkish), places(&english), "{english}");
        for mark in [";", "·", "—", "–", "'", "→", "  "] {
            assert!(!turkish.contains(mark), "{mark} in {turkish}");
        }
        assert_eq!(turkish.trim(), turkish, "{english}");
        let ends = |text: &str| text.ends_with('.');
        assert_eq!(ends(turkish), ends(&english), "{turkish}");
    }
}
