//! D03 checks on the D02 acceptance fixtures (R02 at D03): document mode,
//! doctype never visible, one paragraph with eight words, stylesheet text kept
//! for the style stage, long-page structure.

use std::path::PathBuf;

use dexter_engine::{Document, ParseOptions, QuirksMode, Severity, parse_file};

fn load(name: &str) -> Document {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/acceptance")
        .join(name);
    parse_file(&path, &ParseOptions::default()).expect("fixture parses")
}

fn words(doc: &Document) -> Vec<String> {
    let body = doc.body().expect("body");
    doc.visible_text(body)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

#[test]
fn r02_standards_fixture_is_standards_mode_without_diagnostics() {
    let doc = load("standards.html");
    assert_eq!(doc.mode(), QuirksMode::NoQuirks);
    assert_eq!(doc.doctype().map(|d| d.name.as_str()), Some("html"));
    assert!(doc.diagnostics().is_empty(), "{:?}", doc.diagnostics());
}

#[test]
fn r02_no_doctype_fixture_is_quirks_with_explicit_diagnostics() {
    let doc = load("no-doctype.html");
    assert_eq!(doc.mode(), QuirksMode::Quirks);
    assert!(doc.doctype().is_none());
    let codes: Vec<_> = doc
        .diagnostics()
        .iter()
        .map(|d| (d.severity, d.code))
        .collect();
    assert!(codes.contains(&(Severity::ParseError, "missing-doctype")));
    assert!(codes.contains(&(Severity::Unsupported, "quirks-mode-layout-unsupported")));
}

#[test]
fn r02_both_variants_build_the_same_element_tree() {
    let a = load("standards.html");
    let b = load("no-doctype.html");
    let strip_doctype = |s: String| s.replace("| <!DOCTYPE html>\n", "");
    assert_eq!(strip_doctype(a.debug_dump()), b.debug_dump());
}

#[test]
fn acceptance_page_has_one_paragraph_with_eight_words_and_no_markup_text() {
    for name in ["standards.html", "no-doctype.html"] {
        let doc = load(name);
        let ps = doc.elements_by_name("p");
        assert_eq!(ps.len(), 1, "{name}");
        assert_eq!(
            doc.text_content(ps[0]),
            "one two three four five six seven eight"
        );
        let w = words(&doc);
        assert_eq!(w.len(), 8, "{name}: {w:?}");
        let visible = doc.visible_text(doc.root());
        for forbidden in [
            "doctype",
            "DOCTYPE",
            "{",
            "background-color",
            "<",
            "html",
            "band",
        ] {
            assert!(
                !visible.contains(forbidden),
                "{name}: visible text contains {forbidden:?}"
            );
        }
    }
}

#[test]
fn acceptance_page_keeps_stylesheet_text_for_the_style_stage() {
    let doc = load("standards.html");
    let sheets = doc.style_sheets();
    assert_eq!(sheets.len(), 1);
    let css = &sheets[0].1;
    assert!(css.starts_with("\nbody { margin: 0; padding: 16px;"));
    assert!(css.contains(".band { height: 16px; background-color: #106a55; }"));
    assert!(css.contains("div { background-color: #ff0000; }"));
    assert!(css.ends_with("p { margin: 0; }\n"));
    let band = doc.elements_by_name("div");
    assert_eq!(band.len(), 1);
    assert_eq!(doc.node(band[0]).attr("class"), Some("band"));
    assert_eq!(doc.node(band[0]).child_count(), 0);
}

#[test]
fn long_fixture_has_41_paragraphs_ending_with_marker() {
    let doc = load("long.html");
    assert_eq!(doc.mode(), QuirksMode::NoQuirks);
    let ps = doc.elements_by_name("p");
    assert_eq!(ps.len(), 41);
    for p in &ps[..40] {
        assert_eq!(
            doc.text_content(*p),
            "one two three four five six seven eight"
        );
    }
    assert_eq!(doc.text_content(ps[40]), "End of page");
    // paragraphs are direct body children, in order, after the band
    let body = doc.body().expect("body");
    let kids: Vec<_> = doc.children(body).collect();
    assert_eq!(kids[0].attr("class"), Some("band"));
    assert_eq!(
        kids.len(),
        1 + 41 + 1,
        "band, 41 paragraphs, trailing newline text"
    );
    assert_eq!(kids.last().and_then(|k| k.text()), Some("\n"));
}
