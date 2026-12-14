//! Regression tests for the independent review of Dexter-A-001
//! (findings HQ-A001-01 to HQ-A001-06; HQ-A001-07 is tested in
//! `examples/inspect.rs`). Expected trees follow the WHATWG parsing algorithm
//! and the cited WPT tree-construction cases.

use dexter_engine::{
    DumpOptions, Namespace, NodeData, ParseLimits, ParseOptions, QuirksMode, parse, parse_bytes,
    parse_with,
};
use std::time::{Duration, Instant};

fn body(src: &str) -> String {
    let doc = parse(src).expect("accepted");
    let b = doc.body().expect("body");
    let dump = doc.dump_subtree(b, &DumpOptions::default());
    let mut out = String::new();
    for line in dump.lines().skip(1) {
        out.push_str(line.strip_prefix("| ").unwrap_or(line));
        out.push('\n');
    }
    out
}

// ----- HQ-A001-01: U+0000 in foreign content ---------------------------------

#[test]
fn hq_a001_01_cdata_nul_becomes_replacement_character() {
    // WPT plain-text-unsafe.dat: in foreign content U+0000 -> U+FFFD.
    assert_eq!(
        body("<!doctype html><svg><![CDATA[a\0b]]></svg>"),
        "<svg svg>\n  \"a\u{FFFD}b\"\n"
    );
    assert_eq!(
        body("<!doctype html><svg>v\0w</svg>"),
        "<svg svg>\n  \"v\u{FFFD}w\"\n",
        "ordinary SVG text keeps U+FFFD"
    );
}

#[test]
fn hq_a001_01_nul_is_dropped_at_integration_points() {
    // Character tokens at HTML and MathML text integration points use the
    // in-body rules, which ignore U+0000.
    for (open, close, dump_open) in [
        (
            "<svg><foreignObject>",
            "</foreignObject></svg>",
            "<svg svg>\n  <svg foreignObject>\n    \"ab\"\n",
        ),
        (
            "<svg><desc>",
            "</desc></svg>",
            "<svg svg>\n  <svg desc>\n    \"ab\"\n",
        ),
        (
            "<math><mi>",
            "</mi></math>",
            "<math math>\n  <math mi>\n    \"ab\"\n",
        ),
        (
            "<math><mo>",
            "</mo></math>",
            "<math math>\n  <math mo>\n    \"ab\"\n",
        ),
        (
            "<math><mn>",
            "</mn></math>",
            "<math math>\n  <math mn>\n    \"ab\"\n",
        ),
        (
            "<math><ms>",
            "</ms></math>",
            "<math math>\n  <math ms>\n    \"ab\"\n",
        ),
        (
            "<math><mtext>",
            "</mtext></math>",
            "<math math>\n  <math mtext>\n    \"ab\"\n",
        ),
    ] {
        let src = format!("<!doctype html>{open}a\0b{close}");
        assert_eq!(body(&src), dump_open, "{open}");
    }
    let doc = parse(
        "<!doctype html><math><annotation-xml encoding=\"text/html\">a\0b</annotation-xml></math>",
    )
    .expect("accepted");
    assert_eq!(doc.text_content(doc.body().expect("body")), "ab");
}

#[test]
fn hq_a001_01_nul_in_html_content_is_still_dropped() {
    assert_eq!(body("<!doctype html><p>a\0b</p>"), "<p>\n  \"ab\"\n");
    assert_eq!(
        body("<!doctype html><table>\0<tr><td>x"),
        "<table>\n  <tbody>\n    <tr>\n      <td>\n        \"x\"\n"
    );
    // U+0000 before the doctype is not whitespace: the document has no
    // doctype (WHATWG "initial" insertion mode, "anything else").
    let doc = parse("\0<!doctype html><p>x").expect("accepted");
    assert_eq!(doc.mode(), QuirksMode::Quirks);
    assert!(doc.doctype().is_none());
}

// ----- HQ-A001-02: </p> and </br> in foreign content ------------------------

#[test]
fn hq_a001_02_end_tag_p_breaks_out_of_svg_and_math() {
    // WPT tests26.dat #16 and #18.
    assert_eq!(
        body("<!DOCTYPE html><svg></p><foo>"),
        "<svg svg>\n<p>\n<foo>\n"
    );
    assert_eq!(
        body("<!DOCTYPE html><math></p><foo>"),
        "<math math>\n<p>\n<foo>\n"
    );
    // Control: </br> behaves the same way.
    assert_eq!(
        body("<!DOCTYPE html><svg></br><foo>"),
        "<svg svg>\n<br>\n<foo>\n"
    );
    // An open HTML <p> outside the SVG is closed, not duplicated.
    assert_eq!(
        body("<!DOCTYPE html><p>a<svg><g></p>b"),
        "<p>\n  \"a\"\n  <svg svg>\n    <svg g>\n\"b\"\n"
    );
    // Inside an integration point the end tag is ordinary HTML.
    assert_eq!(
        body("<!DOCTYPE html><svg><foreignObject><p>x</p>y</foreignObject></svg>"),
        "<svg svg>\n  <svg foreignObject>\n    <p>\n      \"x\"\n    \"y\"\n"
    );
}

// ----- HQ-A001-03: only one BOM is removed ----------------------------------

#[test]
fn hq_a001_03_second_bom_is_content() {
    let opts = ParseOptions::default();
    let doc =
        parse_bytes(b"\xEF\xBB\xBF\xEF\xBB\xBF<!doctype html><p>x</p>", &opts).expect("accepted");
    assert_eq!(doc.mode(), QuirksMode::Quirks);
    assert!(doc.doctype().is_none());
    let codes: Vec<_> = doc.diagnostics().iter().map(|d| d.code).collect();
    assert!(codes.contains(&"missing-doctype"), "{codes:?}");
    assert!(codes.contains(&"unexpected-doctype"), "{codes:?}");
    assert_eq!(doc.text_content(doc.body().expect("body")), "\u{FEFF}x");

    // Control: one BOM is removed.
    let doc = parse_bytes(b"\xEF\xBB\xBF<!doctype html><p>x</p>", &opts).expect("accepted");
    assert_eq!(doc.mode(), QuirksMode::NoQuirks);
    assert_eq!(doc.text_content(doc.body().expect("body")), "x");

    // The str API removes one leading U+FEFF too, and only one.
    let doc = parse("\u{FEFF}<!doctype html><p>x").expect("accepted");
    assert_eq!(doc.mode(), QuirksMode::NoQuirks);
    let doc = parse("\u{FEFF}\u{FEFF}<!doctype html><p>x").expect("accepted");
    assert_eq!(doc.mode(), QuirksMode::Quirks);
    assert!(
        doc.debug_dump().contains("\\u{FEFF}"),
        "dump escapes U+FEFF"
    );
}

// ----- HQ-A001-04: SVG script and style ---------------------------------------

#[test]
fn hq_a001_04_svg_script_and_style_are_not_visible_text() {
    let doc = parse(
        "<!doctype html><body>visible<svg><script>alert(1)</script><style>rect{fill:red}</style><text>t</text></svg></body>",
    )
    .expect("accepted");
    assert_eq!(doc.visible_text(doc.body().expect("body")), "visiblet");
    let sheets = doc.style_sheets();
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].1, "rect{fill:red}");
    let style = doc.node(sheets[0].0).element().expect("element");
    assert_eq!(style.namespace(), Namespace::Svg);
    let scripts = doc.scripts();
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0].1, "alert(1)");
    // HTML style sheets keep document order with SVG ones.
    let doc = parse("<style>a{}</style><svg><style>b{}</style></svg><style>c{}</style>")
        .expect("accepted");
    let texts: Vec<_> = doc.style_sheets().into_iter().map(|(_, t)| t).collect();
    assert_eq!(texts, ["a{}", "b{}", "c{}"]);
    // MathML has no style element: its text stays visible.
    let doc = parse("<!doctype html><math><style>m</style></math>").expect("accepted");
    assert_eq!(doc.visible_text(doc.body().expect("body")), "m");
    assert!(doc.style_sheets().is_empty());
}

// ----- HQ-A001-05: deep documents parse in linear time ----------------------

fn deep_options() -> ParseOptions {
    ParseOptions {
        limits: ParseLimits {
            max_depth: 1_000_000,
            max_nodes: 2_000_000,
            ..ParseLimits::default()
        },
    }
}

fn timed(src: &str) -> (dexter_engine::Document, Duration) {
    let t = Instant::now();
    let doc = parse_with(src, &deep_options()).expect("accepted");
    (doc, t.elapsed())
}

#[test]
fn hq_a001_05_raised_depth_limit_stays_linear() {
    // A-001 needed 5.3 s (release) for 40,000 levels and grew with the
    // square of the depth (about 33 s for 100,000). A-002 takes well under a
    // second here even unoptimized; the 5 s bound leaves room for slow
    // machines yet fails for quadratic work.
    let limit = Duration::from_secs(5);
    let n = 100_000;
    let src = format!(
        "<!doctype html>{}x{}<p>after",
        "<div>".repeat(n),
        "</div>".repeat(n)
    );
    let (doc, took) = timed(&src);
    assert_eq!(doc.tree_depth(), n + 2);
    assert!(!doc.depth_limit_reached());
    assert!(
        doc.visible_text(doc.body().expect("body"))
            .ends_with("xafter")
    );
    assert!(took < limit, "{n} levels took {took:?}");

    // Adoption agency on a deep stack: every <a> runs it.
    let m = 20_000;
    let src = format!(
        "<!doctype html>{}{}",
        "<a><div>".repeat(m),
        "</a>".repeat(100)
    );
    let (doc, took) = timed(&src);
    assert!(doc.tree_depth() > m);
    assert!(
        took < Duration::from_secs(20),
        "<a><div> x{m} took {took:?}"
    );

    let src = format!(
        "<!doctype html>{}{}",
        "<b><div>".repeat(m),
        "</b>".repeat(m)
    );
    let (_, took) = timed(&src);
    assert!(
        took < Duration::from_secs(20),
        "<b><div> x{m} took {took:?}"
    );
}

#[test]
fn hq_a001_05_depth_limit_still_holds_after_adoption_agency() {
    // The cached depths must follow nodes the adoption agency moves.
    for max_depth in [4usize, 6, 9, 15] {
        let opts = ParseOptions {
            limits: ParseLimits {
                max_depth,
                ..ParseLimits::default()
            },
        };
        for src in [
            "<a><div><a><div><a><div><p>x<div><div><div><div><div><div><div><div>y",
            "<b><p><i><div></b><div><div><div><div><div><span><span><span>z",
            "<table><a><tr><td><a><div><div><div></a><div><div><div><div>q",
            "<p><b><i><u><s><div></p><div><div><div></b><div><div><div><div>w",
        ] {
            let doc = parse_with(src, &opts).expect("accepted");
            assert!(
                doc.tree_depth() <= max_depth.max(2),
                "max_depth {max_depth}: depth {} for {src:?}",
                doc.tree_depth()
            );
        }
    }
}

// ----- HQ-A001-06: the doctype survives tiny node limits ---------------------

#[test]
fn hq_a001_06_doctype_and_mode_agree_under_tiny_node_limits() {
    let legacy = "<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 3.2 Final//EN\"><p>x";
    for max_nodes in [0usize, 1, 2, 3, 1000] {
        let opts = ParseOptions {
            limits: ParseLimits {
                max_nodes,
                ..ParseLimits::default()
            },
        };
        let doc = parse_with(legacy, &opts).expect("accepted");
        assert_eq!(doc.mode(), QuirksMode::Quirks, "max_nodes {max_nodes}");
        assert!(doc.doctype().is_some(), "max_nodes {max_nodes}");
        let doc = parse_with("<!doctype html><p>x", &opts).expect("accepted");
        assert_eq!(doc.mode(), QuirksMode::NoQuirks, "max_nodes {max_nodes}");
        let first = doc.node(doc.root()).first_child().expect("child");
        assert!(
            matches!(first.data(), NodeData::Doctype(_)),
            "max_nodes {max_nodes}"
        );
        // Without a doctype the mode is quirks either way.
        let doc = parse_with("<p>x", &opts).expect("accepted");
        assert_eq!(doc.mode(), QuirksMode::Quirks);
        assert!(doc.doctype().is_none());
    }
}
