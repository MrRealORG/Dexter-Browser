//! D03 / R04, R26, R27: limits, recovery and handle safety.
//!
//! Depth counting rule (also in `ParseLimits::max_depth`): depth is the
//! length of the stack of open elements; `html` = 1, `body` = 2, a `div`
//! directly in `body` = 3.

use dexter_engine::{
    Document, NodeData, ParseError, ParseLimits, ParseOptions, Severity, parse, parse_with,
};

fn opts(f: impl FnOnce(&mut ParseLimits)) -> ParseOptions {
    let mut o = ParseOptions::default();
    f(&mut o.limits);
    o
}

/// `n` nested divs (each with a marker text), then closed.
fn nested_divs(n: usize) -> String {
    let mut s = String::from("<!doctype html><body>");
    for i in 0..n {
        s.push_str(&format!("<div id=d{i}>"));
    }
    s.push_str("deep");
    for _ in 0..n {
        s.push_str("</div>");
    }
    s.push_str("<p id=after>after</p>");
    s
}

fn codes(doc: &Document) -> Vec<&'static str> {
    doc.diagnostics().iter().map(|d| d.code).collect()
}

const SMALL_VALID: &str = "<!doctype html><p id=a class=b>small <b>valid</b> page</p>";
const SMALL_VALID_DUMP: &str = "#document\n| <!DOCTYPE html>\n| <html>\n|   <head>\n|   <body>\n|     <p>\n|       id=\"a\"\n|       class=\"b\"\n|       \"small \"\n|       <b>\n|         \"valid\"\n|       \" page\"\n";

fn assert_small_page_ok() {
    let doc = parse(SMALL_VALID).expect("small page accepted");
    assert_eq!(doc.debug_dump(), SMALL_VALID_DUMP);
    assert!(doc.diagnostics().is_empty());
}

#[test]
fn r04_depth_exactly_at_limit_is_accepted() {
    // 10 divs inside body: deepest div has depth 2 + 10 = 12
    let o = opts(|l| l.max_depth = 12);
    let doc = parse_with(&nested_divs(10), &o).expect("accepted");
    assert!(!doc.depth_limit_reached());
    assert_eq!(doc.max_open_depth(), 12);
    assert_eq!(doc.tree_depth(), 12);
    assert_eq!(doc.elements_by_name("div").len(), 10);
    assert!(!codes(&doc).contains(&"nesting-limit-reached"));
    let d9 = doc.element_by_id("d9").expect("deepest div");
    assert_eq!(doc.text_content(d9), "deep");
}

#[test]
fn r04_one_level_above_limit_is_controlled_and_recovers() {
    let o = opts(|l| l.max_depth = 12);
    let doc = parse_with(&nested_divs(11), &o).expect("accepted, not panicking");
    assert!(doc.depth_limit_reached());
    assert_eq!(doc.max_open_depth(), 12);
    assert_eq!(doc.tree_depth(), 12);
    // the 11th div is suppressed; its text attaches to the 10th
    assert_eq!(doc.elements_by_name("div").len(), 10);
    assert!(doc.element_by_id("d10").is_none());
    assert_eq!(
        doc.text_content(doc.element_by_id("d9").expect("d9")),
        "deep"
    );
    let diag = doc
        .diagnostics()
        .iter()
        .find(|d| d.code == "nesting-limit-reached")
        .expect("diagnostic");
    assert_eq!(diag.severity, Severity::Limit);
    assert!(diag.detail.contains("max_depth=12"));
    // recovery: the paragraph after the deep block is a body child again
    let after = doc.element_by_id("after").expect("p after");
    let parent = doc.node(after).parent().expect("parent");
    assert_eq!(parent.element_name(), Some("body"));
}

#[test]
fn r04_far_above_limit_stays_bounded_and_recovers() {
    let o = opts(|l| l.max_depth = 64);
    let doc = parse_with(&nested_divs(5000), &o).expect("accepted");
    assert_eq!(doc.max_open_depth(), 64);
    assert_eq!(doc.tree_depth(), 64);
    assert_eq!(doc.elements_by_name("div").len(), 62);
    let after = doc.element_by_id("after").expect("p after");
    assert_eq!(
        doc.node(after).parent().and_then(|p| p.element_name()),
        Some("body")
    );
    assert!(codes(&doc).contains(&"nesting-limit-summary"));
    assert_small_page_ok();
}

#[test]
fn r04_default_limit_handles_100k_unclosed_nesting() {
    let mut s = String::new();
    for _ in 0..100_000 {
        s.push_str("<span>");
    }
    s.push('x');
    let doc = parse(&s).expect("accepted");
    assert_eq!(doc.max_open_depth(), ParseLimits::DEFAULT.max_depth);
    assert!(doc.tree_depth() <= ParseLimits::DEFAULT.max_depth);
    assert!(doc.depth_limit_reached());
    // walking and dumping a deep document is iterative and safe
    assert!(doc.debug_dump().len() > 1000);
    assert!(!doc.to_html().is_empty());
    assert_small_page_ok();
}

#[test]
fn r04_suppressed_raw_text_element_stays_inert_and_hidden() {
    let o = opts(|l| l.max_depth = 3);
    let doc = parse_with(
        "<body><div><script>alert('<p>x</p>')</script><style>p{}</style>y</div><p>z</p>",
        &o,
    )
    .expect("accepted");
    // div is depth 3; script/style would be depth 4 and are suppressed
    assert!(doc.scripts().is_empty());
    assert!(doc.style_sheets().is_empty());
    let vis = doc.visible_text(doc.root());
    assert_eq!(
        vis, "yz",
        "suppressed script/style text must not become visible"
    );
    assert_eq!(doc.elements_by_name("p").len(), 1);
}

#[test]
fn r04_suppressed_formatting_and_void_elements() {
    let o = opts(|l| l.max_depth = 3);
    let doc = parse_with("<body><div><b>bold</b><br><i>it</i></div>tail", &o).expect("accepted");
    assert_eq!(doc.elements_by_name("b").len(), 0);
    assert_eq!(doc.elements_by_name("br").len(), 0);
    let div = doc.elements_by_name("div")[0];
    assert_eq!(doc.text_content(div), "boldit");
    let body = doc.body().expect("body");
    assert_eq!(
        doc.node(body).last_child().and_then(|n| n.text()),
        Some("tail")
    );
}

#[test]
fn r04_tree_depth_is_bounded_when_form_end_shortens_the_stack() {
    // </form> removes the form from the stack while its child stays open, so
    // the stack is shorter than the tree; the limit also counts tree depth.
    let o = opts(|l| l.max_depth = 20);
    let doc = parse_with(&"<form><i></form>".repeat(2000), &o).expect("accepted");
    assert!(doc.tree_depth() <= 20, "tree depth {}", doc.tree_depth());
    assert!(doc.depth_limit_reached());
    assert_small_page_ok();
}

#[test]
fn r04_foster_parenting_at_the_limit() {
    let o = opts(|l| l.max_depth = 5);
    let doc = parse_with(
        "<body><div><table><tr><td><b>x</b></td></tr></table>y<p>z",
        &o,
    )
    .expect("accepted");
    assert!(doc.tree_depth() <= 5);
    assert!(doc.max_open_depth() <= 5);
    let vis = doc.visible_text(doc.root());
    assert_eq!(vis, "xyz");
}

#[test]
fn r04_input_too_large_is_refused_then_next_parse_works() {
    let o = opts(|l| l.max_input_bytes = 1024);
    let big = "<p>x</p>".repeat(200);
    let err = parse_with(&big, &o).expect_err("refused");
    assert_eq!(
        err,
        ParseError::InputTooLarge {
            len: 1600,
            limit: 1024
        }
    );
    assert!(err.to_string().contains("input-too-large"));
    // exactly at the limit is accepted
    let at = "a".repeat(1024);
    assert!(parse_with(&at, &o).is_ok());
    assert_small_page_ok();
}

#[test]
fn node_limit_stops_parsing_with_a_valid_tree() {
    let o = opts(|l| l.max_nodes = 50);
    let src = "<!doctype html>".to_string() + &"<p>para</p>".repeat(1000);
    let doc = parse_with(&src, &o).expect("accepted");
    assert!(doc.node_limit_reached());
    assert!(doc.node_count() <= 50, "count {}", doc.node_count());
    let c = codes(&doc);
    assert!(c.contains(&"node-limit-reached"));
    assert!(c.contains(&"parsing-stopped"));
    assert!(doc.body().is_some());
    assert_small_page_ok();
}

#[test]
fn tiny_node_limit_still_has_html_head_body() {
    let o = opts(|l| l.max_nodes = 1);
    let doc = parse_with("<!--c--><!doctype html><p>x", &o).expect("accepted");
    assert!(doc.document_element().is_some());
    assert!(doc.head().is_some());
    assert!(doc.body().is_some());
    assert!(doc.node_count() <= 4);
}

#[test]
fn attribute_limit_keeps_first_attributes() {
    let o = opts(|l| l.max_attributes = 3);
    let mut src = String::from("<p");
    for i in 0..100 {
        src.push_str(&format!(" a{i}={i}"));
    }
    src.push_str(">x");
    let doc = parse_with(&src, &o).expect("accepted");
    let p = doc.elements_by_name("p")[0];
    let names: Vec<_> = doc
        .node(p)
        .attributes()
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(names, ["a0", "a1", "a2"]);
    assert_eq!(
        codes(&doc)
            .iter()
            .filter(|c| **c == "attribute-limit-reached")
            .count(),
        1
    );
}

#[test]
fn diagnostics_are_capped_but_counted() {
    let o = opts(|l| l.max_diagnostics = 5);
    let doc = parse_with(&"</x>".repeat(100), &o).expect("accepted");
    assert_eq!(doc.diagnostics().len(), 5);
    assert!(doc.diagnostic_total() >= 100);
}

#[test]
fn zero_limits_do_not_panic() {
    let o = opts(|l| {
        l.max_depth = 0;
        l.max_nodes = 0;
        l.max_attributes = 0;
        l.max_diagnostics = 0;
    });
    let doc = parse_with("<!doctype html><div a=1><p>x</div>", &o).expect("accepted");
    assert!(doc.body().is_some());
    assert!(doc.diagnostics().is_empty());
    let o = opts(|l| l.max_input_bytes = 0);
    assert!(parse_with("", &o).is_ok());
    assert!(parse_with("x", &o).is_err());
}

#[test]
fn r26_handles_from_a_dropped_document_never_resolve_in_a_new_one() {
    let (old_id, old_index) = {
        let a = parse("<p id=x>old</p>").expect("accepted");
        let id = a.element_by_id("x").expect("x");
        (id, id.index())
    };
    // same shape, so the same arena index exists in the new document
    let b = parse("<p id=x>new</p>").expect("accepted");
    let new_id = b.element_by_id("x").expect("x");
    assert_eq!(new_id.index(), old_index);
    assert_ne!(new_id, old_id);
    assert!(b.get(old_id).is_none(), "stale handle must not resolve");
    assert_eq!(b.children(old_id).count(), 0);
    assert_eq!(b.descendants(old_id).count(), 0);
    assert_eq!(b.dump_subtree(old_id, &Default::default()), "");
    assert_eq!(b.outer_html(old_id), "");
    let mismatches = (0..100)
        .map(|_| parse("<p>").expect("accepted"))
        .filter(|d| d.get(old_id).is_some() || d.get(new_id).is_some())
        .count();
    assert_eq!(mismatches, 0);
}

#[test]
fn r26_handles_from_a_live_other_document_do_not_resolve() {
    let a = parse("<p>a</p>").expect("accepted");
    let b = parse("<p>b</p>").expect("accepted");
    let pa = a.elements_by_name("p")[0];
    assert!(b.get(pa).is_none());
    assert!(a.get(pa).is_some());
    assert_ne!(a.id(), b.id());
}

#[test]
fn r27_large_then_small_documents_release_capacity() {
    let giant = "<p>x</p>".repeat(30_000);
    let small = "<p>y</p>";
    let mut small_reports = Vec::new();
    for _round in 0..2 {
        let g = parse(&giant).expect("accepted");
        let gr = g.memory_report();
        assert!(gr.nodes > 60_000);
        assert_eq!(
            gr.node_capacity, gr.nodes,
            "arena shrunk to fit after parse"
        );
        drop(g);
        for _ in 0..20 {
            let s = parse(small).expect("accepted");
            small_reports.push(s.memory_report());
        }
    }
    for r in &small_reports {
        assert!(r.nodes < 10);
        assert_eq!(r.node_capacity, r.nodes);
        assert!(r.arena_bytes < 1024, "{r:?}");
    }
    assert!(
        small_reports.windows(2).all(|w| w[0] == w[1]),
        "small loads are identical"
    );
}

#[test]
fn text_nodes_never_attach_to_the_document_node() {
    let doc = parse("x").expect("accepted");
    for n in doc.children(doc.root()) {
        assert!(!matches!(n.data(), NodeData::Text(_)));
    }
}
