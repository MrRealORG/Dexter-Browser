//! D03 input handling: bytes, UTF-8 errors, BOM, newlines, files.

use std::path::PathBuf;

use dexter_engine::{
    LoadError, ParseError, ParseOptions, Severity, parse, parse_bytes, parse_file,
};

fn opts() -> ParseOptions {
    ParseOptions::default()
}

#[test]
fn invalid_utf8_is_replaced_and_reported_once() {
    let bytes = b"<p>ok \xFF\xFE bad \xC3 end</p>";
    let doc = parse_bytes(bytes, &opts()).expect("accepted");
    let text = doc.visible_text(doc.root());
    assert_eq!(text, "ok \u{FFFD}\u{FFFD} bad \u{FFFD} end");
    let d: Vec<_> = doc
        .diagnostics()
        .iter()
        .filter(|d| d.code == "invalid-utf8")
        .collect();
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].severity, Severity::Input);
    assert!(
        d[0].detail.starts_with("3 invalid UTF-8 sequence(s)"),
        "{}",
        d[0].detail
    );
    assert_eq!((d[0].line, d[0].column), (1, 7));
}

#[test]
fn utf8_bom_is_removed_from_bytes_and_str() {
    let doc = parse_bytes(b"\xEF\xBB\xBF<!doctype html><p>x", &opts()).expect("accepted");
    assert_eq!(doc.mode(), dexter_engine::QuirksMode::NoQuirks);
    let doc = parse("\u{FEFF}<!doctype html><p>x").expect("accepted");
    assert_eq!(doc.mode(), dexter_engine::QuirksMode::NoQuirks);
    assert_eq!(doc.visible_text(doc.root()), "x");
}

#[test]
fn valid_utf8_bytes_match_str_parsing() {
    let src = "<p id=a>Hi <span class=name>پاکستان</span>!\r\n</p>";
    let a = parse(src).expect("accepted");
    let b = parse_bytes(src.as_bytes(), &opts()).expect("accepted");
    assert_eq!(a.debug_dump(), b.debug_dump());
    assert!(b.diagnostics().iter().all(|d| d.code != "invalid-utf8"));
}

#[test]
fn diagnostics_report_line_and_column_after_crlf() {
    let doc = parse("<!doctype html>\r\n<p>\r\n  </span>").expect("accepted");
    let d = doc
        .diagnostics()
        .iter()
        .find(|d| d.code == "unexpected-end-tag")
        .expect("diagnostic");
    assert_eq!(d.line, 3);
    assert_eq!(d.detail, "span");
}

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

#[test]
fn parse_file_reads_a_local_fixture() {
    let doc = parse_file(&fixture("article.html"), &opts()).expect("parses");
    assert!(doc.body().is_some());
    assert!(doc.input_bytes() > 0);
}

#[test]
fn parse_file_missing_path_is_an_io_error() {
    match parse_file(&fixture("does-not-exist.html"), &opts()) {
        Err(LoadError::Io(_)) => {}
        other => panic!("expected io error, got {other:?}"),
    }
}

#[test]
fn parse_file_refuses_oversized_files_without_loading_them() {
    let mut o = opts();
    o.limits.max_input_bytes = 100;
    match parse_file(&fixture("acceptance/long.html"), &o) {
        Err(LoadError::Parse(ParseError::InputTooLarge { len, limit })) => {
            assert_eq!(limit, 100);
            assert_eq!(len, 101, "reading stops one byte past the limit");
        }
        other => panic!("expected refusal, got {other:?}"),
    }
}

#[test]
fn parse_bytes_refuses_oversized_input() {
    let mut o = opts();
    o.limits.max_input_bytes = 3;
    assert!(matches!(
        parse_bytes(b"abcd", &o),
        Err(ParseError::InputTooLarge { len: 4, limit: 3 })
    ));
}
