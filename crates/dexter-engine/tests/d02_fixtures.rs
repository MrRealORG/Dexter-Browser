//! D02 / R02: acceptance fixtures and their expected values.
//!
//! These tests read the files with plain string handling only. They do not
//! use the parser (that is `d03_acceptance.rs`) and they do not implement
//! layout (D05). The wrap check below is a reference greedy word wrap over
//! fixed 8 px advances used only to confirm that the hand-written
//! expectations are arithmetically consistent with each other.

use std::collections::BTreeMap;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    let path = root().join(rel);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    String::from_utf8(bytes).unwrap_or_else(|e| panic!("{rel} is not UTF-8: {e}"))
}

/// section name -> list of (key, value) in file order.
type Expected = BTreeMap<String, Vec<(String, String)>>;

fn parse_expected(text: &str) -> Result<Expected, String> {
    let mut out: Expected = BTreeMap::new();
    let mut section: Option<String> = None;
    for (n, line) in text.lines().enumerate() {
        let n = n + 1;
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[') {
            let name = name
                .strip_suffix(']')
                .ok_or(format!("line {n}: unterminated section header"))?;
            if out.contains_key(name) {
                return Err(format!("line {n}: duplicate section [{name}]"));
            }
            out.insert(name.to_string(), Vec::new());
            section = Some(name.to_string());
            continue;
        }
        let sec = section
            .as_ref()
            .ok_or(format!("line {n}: entry before any section"))?;
        let (k, v) = line
            .split_once(": ")
            .ok_or(format!("line {n}: expected `key: value`"))?;
        if k.is_empty() || !k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return Err(format!("line {n}: bad key {k:?}"));
        }
        if v.trim() != v || v.is_empty() {
            return Err(format!("line {n}: value has stray whitespace or is empty"));
        }
        let entries = out.get_mut(sec).expect("section exists");
        if k != "sample" && entries.iter().any(|(ek, _)| ek == k) {
            return Err(format!("line {n}: duplicate key {k} in [{sec}]"));
        }
        entries.push((k.to_string(), v.to_string()));
    }
    Ok(out)
}

fn expected() -> Expected {
    parse_expected(&read("fixtures/acceptance/expected.txt")).expect("expected.txt is well formed")
}

fn get<'a>(e: &'a Expected, section: &str, key: &str) -> &'a str {
    e.get(section)
        .unwrap_or_else(|| panic!("missing section [{section}]"))
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("missing key {key} in [{section}]"))
}

fn num(e: &Expected, section: &str, key: &str) -> u32 {
    get(e, section, key)
        .parse()
        .unwrap_or_else(|_| panic!("[{section}] {key} is not a number"))
}

fn nums(e: &Expected, section: &str, key: &str) -> Vec<u32> {
    get(e, section, key)
        .split(',')
        .map(|s| {
            s.parse()
                .unwrap_or_else(|_| panic!("[{section}] {key}: bad list"))
        })
        .collect()
}

fn lines(e: &Expected, section: &str) -> Vec<String> {
    get(e, section, "lines")
        .split(" / ")
        .map(str::to_string)
        .collect()
}

/// Reference greedy wrap: fixed advance, breaks only at spaces, spaces at
/// line edges removed.
fn greedy_wrap(text: &str, available_px: u32, advance: u32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let candidate_chars = if cur.is_empty() {
            word.chars().count()
        } else {
            cur.chars().count() + 1 + word.chars().count()
        } as u32;
        if cur.is_empty() || candidate_chars * advance <= available_px {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        } else {
            out.push(std::mem::take(&mut cur));
            cur.push_str(word);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

const PARAGRAPH: &str = "one two three four five six seven eight";

#[test]
fn r02_fixture_files_exist_and_are_clean_utf8_with_lf() {
    for f in [
        "fixtures/acceptance/standards.html",
        "fixtures/acceptance/no-doctype.html",
        "fixtures/acceptance/long.html",
        "fixtures/acceptance/expected.txt",
    ] {
        let s = read(f);
        assert!(!s.is_empty(), "{f} is empty");
        assert!(!s.contains('\r'), "{f} contains CR");
        assert!(s.ends_with('\n'), "{f} lacks a final newline");
        assert!(!s.starts_with('\u{FEFF}'), "{f} has a BOM");
    }
}

#[test]
fn r02_standards_fixture_matches_testing_readme_exactly() {
    let readme = read("testing/README.md");
    let start = readme
        .find("```html\n")
        .expect("html block in testing/README.md")
        + 8;
    let len = readme[start..].find("\n```").expect("closing fence");
    let block = format!("{}\n", &readme[start..start + len]);
    assert_eq!(read("fixtures/acceptance/standards.html"), block);
}

#[test]
fn r02_no_doctype_variant_is_standards_minus_the_doctype_line() {
    let standards = read("fixtures/acceptance/standards.html");
    let no_doctype = read("fixtures/acceptance/no-doctype.html");
    assert_eq!(
        standards.strip_prefix("<!doctype html>\n"),
        Some(no_doctype.as_str())
    );
    assert!(!no_doctype.to_ascii_lowercase().contains("doctype"));
    assert!(no_doctype.starts_with("<html>"));
}

#[test]
fn r02_long_variant_repeats_paragraph_40_times_then_end_marker() {
    let standards = read("fixtures/acceptance/standards.html");
    let long = read("fixtures/acceptance/long.html");
    let head = standards.split("<body>").next().expect("head part");
    assert!(
        long.starts_with(head),
        "long page shares the standards head"
    );
    let para = format!("<p>{PARAGRAPH}</p>");
    assert_eq!(long.matches(&para).count(), 40);
    assert_eq!(long.matches("<p>").count(), 41);
    assert!(long.contains("<body><div class=\"band\"></div><p>one"));
    assert!(long.ends_with("<p>End of page</p></body></html>\n"));
    // no whitespace between body content, so no inter-paragraph text nodes
    let body = long.split("<body>").nth(1).expect("body part");
    assert!(!body.trim_end().contains('\n'));
}

#[test]
fn r02_expected_file_is_well_formed_and_complete() {
    let e = expected();
    for section in [
        "fixtures",
        "metrics",
        "document",
        "viewport 240x120",
        "viewport 128x120",
        "width 247",
        "width 248",
        "resize",
        "pixels 240x120",
        "repeat",
        "long",
        "long 240x120 derived",
        "long 128x120 derived",
    ] {
        assert!(e.contains_key(section), "missing [{section}]");
    }
    for (_, file) in &e["fixtures"] {
        assert!(
            root().join("fixtures/acceptance").join(file).is_file(),
            "{file} listed but missing"
        );
    }
    assert_eq!(get(&e, "document", "standards_mode"), "standards");
    assert_eq!(get(&e, "document", "no_doctype_mode"), "quirks");
    assert_eq!(get(&e, "document", "paragraph_text"), PARAGRAPH);
    assert_eq!(num(&e, "document", "words"), 8);
    let samples: Vec<_> = e["pixels 240x120"]
        .iter()
        .filter(|(k, _)| k == "sample")
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(samples, ["20,20 #106a55 opaque", "4,4 #ffffff opaque"]);
}

#[test]
fn r02_expected_parser_rejects_malformed_expectation_files() {
    assert!(
        parse_expected("key: value\n").is_err(),
        "entry before section"
    );
    assert!(parse_expected("[a\n").is_err(), "unterminated header");
    assert!(
        parse_expected("[a]\nnovalue\n").is_err(),
        "missing separator"
    );
    assert!(
        parse_expected("[a]\nk: 1\nk: 2\n").is_err(),
        "duplicate key"
    );
    assert!(parse_expected("[a]\n[a]\n").is_err(), "duplicate section");
    assert!(parse_expected("[a]\nBad: 1\n").is_err(), "bad key");
    assert!(parse_expected("[a]\nk:  1\n").is_err(), "stray whitespace");
    assert!(parse_expected("# c\n\n[a]\nk: v\n").is_ok());
}

#[test]
fn r02_viewport_expectations_are_arithmetically_consistent() {
    let e = expected();
    let adv = num(&e, "metrics", "char_advance");
    let lh = num(&e, "metrics", "line_height");
    let pad = num(&e, "metrics", "body_padding");
    assert_eq!((adv, lh, pad), (8, 16, 16));
    for (sec, width) in [("viewport 240x120", 240), ("viewport 128x120", 128)] {
        let cw = num(&e, sec, "content_width");
        assert_eq!(cw, width - 2 * pad, "{sec} content width");
        assert_eq!(num(&e, sec, "content_chars"), cw / adv, "{sec} chars");
        assert_eq!(
            nums(&e, sec, "band_rect"),
            vec![pad, pad, pad + cw, pad + lh],
            "{sec} band"
        );
        let expect_lines = lines(&e, sec);
        assert_eq!(greedy_wrap(PARAGRAPH, cw, adv), expect_lines, "{sec} wrap");
        let tops: Vec<u32> = (0..expect_lines.len() as u32)
            .map(|i| 2 * pad + i * lh)
            .collect();
        assert_eq!(nums(&e, sec, "line_tops"), tops, "{sec} line tops");
        assert_eq!(
            num(&e, sec, "paragraph_height"),
            lh * expect_lines.len() as u32
        );
    }
}

#[test]
fn r02_one_pixel_wrap_change_expectations_247_248() {
    let e = expected();
    let a247 = num(&e, "width 247", "available");
    let a248 = num(&e, "width 248", "available");
    assert_eq!((a247, a248), (247 - 32, 248 - 32));
    // first six words with internal spaces
    let six: String = PARAGRAPH.split(' ').take(6).collect::<Vec<_>>().join(" ");
    assert_eq!(six.chars().count() as u32 * 8, 216);
    assert_eq!(num(&e, "width 248", "first_six_words_width"), 216);
    assert_eq!(greedy_wrap(PARAGRAPH, a247, 8), lines(&e, "width 247"));
    assert_eq!(greedy_wrap(PARAGRAPH, a248, 8), lines(&e, "width 248"));
    // both widths give two lines; the content differs
    assert_eq!(lines(&e, "width 247").len(), 2);
    assert_eq!(lines(&e, "width 248").len(), 2);
    assert_ne!(lines(&e, "width 247"), lines(&e, "width 248"));
    assert_eq!(nums(&e, "resize", "sequence"), vec![247, 248, 247]);
}

#[test]
fn r02_long_page_derived_values_are_consistent() {
    let e = expected();
    let repeats = num(&e, "long", "paragraph_repeats");
    assert_eq!(num(&e, "long", "paragraphs"), repeats + 1);
    assert_eq!(get(&e, "long", "last_paragraph_text"), "End of page");
    for (sec, width) in [
        ("long 240x120 derived", 240u32),
        ("long 128x120 derived", 128),
    ] {
        let cw = width - 32;
        let per_para = greedy_wrap(PARAGRAPH, cw, 8).len() as u32;
        let marker_lines = greedy_wrap("End of page", cw, 8).len() as u32;
        let marker_top = 16 + 16 + repeats * per_para * 16;
        let height = marker_top + marker_lines * 16 + 16;
        assert_eq!(num(&e, sec, "marker_line_top"), marker_top, "{sec}");
        assert_eq!(num(&e, sec, "document_height"), height, "{sec}");
        assert_eq!(num(&e, sec, "max_scroll"), height - 120, "{sec}");
        // marker offscreen at the top, visible at max scroll
        assert!(marker_top >= 120);
        assert!(marker_top >= height - 120 && marker_top + 16 <= height);
    }
}
