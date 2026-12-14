//! D03 / R03: tree construction against reviewed expectations.
//!
//! Expected trees were written by hand from the WHATWG parsing algorithm
//! (several match well-known html5lib tree-construction cases). Each test
//! names the rule it exercises.

use dexter_engine::{DumpOptions, NodeData, QuirksMode, parse};

/// Debug dump of the body's children, re-indented so that body children
/// start at column 0.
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

fn full(src: &str) -> String {
    parse(src).expect("accepted").debug_dump()
}

fn codes(src: &str) -> Vec<&'static str> {
    parse(src)
        .expect("accepted")
        .diagnostics()
        .iter()
        .map(|d| d.code)
        .collect()
}

// ----- R03 core case and variations -----------------------------------------

#[test]
fn r03_paragraph_with_span_three_children_in_order() {
    let src = r#"<p id="a">Hi <span class="name">پاکستان</span>!</p>"#;
    let doc = parse(src).expect("accepted");
    let p = doc.element_by_id("a").expect("p#a");
    let p_ref = doc.node(p);
    assert_eq!(p_ref.element_name(), Some("p"));
    assert_eq!(p_ref.attr("id"), Some("a"));
    let kids: Vec<_> = doc.children(p).collect();
    assert_eq!(kids.len(), 3);
    assert_eq!(kids[0].text(), Some("Hi "), "space after Hi is preserved");
    assert_eq!(kids[1].element_name(), Some("span"));
    assert_eq!(kids[1].attr("class"), Some("name"));
    assert_eq!(doc.text_content(kids[1].id()), "پاکستان");
    assert_eq!(kids[2].text(), Some("!"));
    assert_eq!(
        body(src),
        "<p>\n  id=\"a\"\n  \"Hi \"\n  <span>\n    class=\"name\"\n    \"پاکستان\"\n  \"!\"\n"
    );
}

#[test]
fn r03_changed_strings_nesting_and_class_are_reflected() {
    let src = r#"<div class="outer x"><p id='b'>Yo <em class=k>deep <span title="t &amp; u">ok</span></em>?</p></div>"#;
    assert_eq!(
        body(src),
        "<div>\n  class=\"outer x\"\n  <p>\n    id=\"b\"\n    \"Yo \"\n    <em>\n      class=\"k\"\n      \"deep \"\n      <span>\n        title=\"t & u\"\n        \"ok\"\n    \"?\"\n"
    );
}

#[test]
fn r03_omitted_paragraph_end_tags_are_implied() {
    assert_eq!(
        body("<p>one<p>two<div>three</div>"),
        "<p>\n  \"one\"\n<p>\n  \"two\"\n<div>\n  \"three\"\n"
    );
}

#[test]
fn r03_input_ending_mid_tag_drops_the_partial_tag() {
    assert_eq!(body("<p>text<span class=\"x"), "<p>\n  \"text\"\n");
    assert_eq!(
        codes("<!doctype html><p>text<span class=\"x"),
        vec!["eof-in-tag"]
    );
    assert_eq!(body("<div>a<"), "<div>\n  \"a<\"\n");
    assert_eq!(body("<div>a</di"), "<div>\n  \"a\"\n");
}

#[test]
fn r03_unclosed_elements_at_eof_are_closed() {
    assert_eq!(body("<div><p>text"), "<div>\n  <p>\n    \"text\"\n");
    assert!(codes("<!doctype html><div><p>text").contains(&"eof-with-open-elements"));
}

#[test]
fn r03_attribute_quoting_case_duplicates_and_empty_values() {
    let src = "<p ID=1 id=2 Class='a b' title=\"x 'y'\" data-x=c&amp;d hidden empty=\"\">t</p>";
    let doc = parse(src).expect("accepted");
    let p = doc.elements_by_name("p")[0];
    let attrs: Vec<(&str, &str)> = doc
        .node(p)
        .attributes()
        .iter()
        .map(|a| (a.name.as_str(), a.value.as_str()))
        .collect();
    assert_eq!(
        attrs,
        vec![
            ("id", "1"),
            ("class", "a b"),
            ("title", "x 'y'"),
            ("data-x", "c&d"),
            ("hidden", ""),
            ("empty", ""),
        ]
    );
    assert!(
        doc.diagnostics()
            .iter()
            .any(|d| d.code == "duplicate-attribute" && d.detail == "id")
    );
}

// ----- document structure ---------------------------------------------------

#[test]
fn empty_document_gets_implied_structure() {
    assert_eq!(full(""), "#document\n| <html>\n|   <head>\n|   <body>\n");
    assert_eq!(parse("").expect("accepted").mode(), QuirksMode::Quirks);
}

#[test]
fn whitespace_only_document() {
    assert_eq!(
        full("  \n\t "),
        "#document\n| <html>\n|   <head>\n|   <body>\n"
    );
}

#[test]
fn comments_go_where_the_spec_puts_them() {
    let src = "<!--a--><!doctype html><html><!--b--><head></head><!--c--><body></body><!--d--></html><!--e-->";
    // the doctype after a comment is still the first doctype token
    assert_eq!(
        full(src),
        "#document\n| <!-- a -->\n| <!DOCTYPE html>\n| <html>\n|   <!-- b -->\n|   <head>\n|   <!-- c -->\n|   <body>\n|   <!-- d -->\n| <!-- e -->\n"
    );
}

#[test]
fn stray_doctype_is_ignored() {
    let doc = parse("<!doctype html><p>a<!doctype html>b").expect("accepted");
    assert_eq!(doc.visible_text(doc.body().expect("body")), "ab");
    assert!(
        doc.diagnostics()
            .iter()
            .any(|d| d.code == "unexpected-doctype")
    );
}

#[test]
fn head_content_and_implied_head_body() {
    assert_eq!(
        full("<title>T</title><meta charset=utf-8><p>x"),
        "#document\n| <html>\n|   <head>\n|     <title>\n|       \"T\"\n|     <meta>\n|       charset=\"utf-8\"\n|   <body>\n|     <p>\n|       \"x\"\n"
    );
}

#[test]
fn late_head_elements_are_moved_into_head() {
    let d = full("<html><head></head><style>s</style><body>");
    assert_eq!(
        d,
        "#document\n| <html>\n|   <head>\n|     <style>\n|       \"s\"\n|   <body>\n"
    );
}

#[test]
fn second_html_and_body_tags_merge_attributes() {
    let d = full("<html a=1><body b=2><html a=9 c=3><body b=8 d=4>");
    assert_eq!(
        d,
        "#document\n| <html>\n|   a=\"1\"\n|   c=\"3\"\n|   <head>\n|   <body>\n|     b=\"2\"\n|     d=\"4\"\n"
    );
}

#[test]
fn text_after_body_and_html_goes_into_body() {
    assert_eq!(body("<p>a</p></body>b</html>c"), "<p>\n  \"a\"\n\"bc\"\n");
}

// ----- implied end tags and auto-closing -------------------------------------

#[test]
fn list_items_auto_close() {
    assert_eq!(
        body("<ul><li>a<li>b<ul><li>c</ul><li>d</ul>"),
        "<ul>\n  <li>\n    \"a\"\n  <li>\n    \"b\"\n    <ul>\n      <li>\n        \"c\"\n  <li>\n    \"d\"\n"
    );
}

#[test]
fn definition_list_items_auto_close() {
    assert_eq!(
        body("<dl><dt>a<dd>b<dt>c</dl>"),
        "<dl>\n  <dt>\n    \"a\"\n  <dd>\n    \"b\"\n  <dt>\n    \"c\"\n"
    );
}

#[test]
fn headings_do_not_nest() {
    assert_eq!(
        body("<h1>a<h2>b</h1>c"),
        "<h1>\n  \"a\"\n<h2>\n  \"b\"\n\"c\"\n"
    );
}

#[test]
fn stray_end_p_creates_an_empty_paragraph_and_end_br_is_br() {
    assert_eq!(body("<body></p></br>"), "<p>\n<br>\n");
    // before <body> exists, a stray </p> is ignored (before-html rules)
    assert_eq!(body("</p>x"), "\"x\"\n");
}

#[test]
fn options_auto_close() {
    assert_eq!(
        body("<select><option>a<option>b<optgroup><option>c</select>x"),
        "<select>\n  <option>\n    \"a\"\n  <option>\n    \"b\"\n  <optgroup>\n    <option>\n      \"c\"\n\"x\"\n"
    );
}

#[test]
fn select_ignores_disallowed_tags() {
    assert_eq!(
        body("<select><div>a</div><b>b</b></select>"),
        "<select>\n  \"ab\"\n"
    );
}

#[test]
fn void_elements_have_no_children() {
    assert_eq!(
        body("<p>a<br>b<img src=x.png alt='y'>c<hr>d"),
        "<p>\n  \"a\"\n  <br>\n  \"b\"\n  <img>\n    src=\"x.png\"\n    alt=\"y\"\n  \"c\"\n<hr>\n\"d\"\n"
    );
}

#[test]
fn self_closing_syntax_on_non_void_html_is_ignored() {
    assert_eq!(body("<div/>x"), "<div>\n  \"x\"\n");
    assert!(
        codes("<!doctype html><div/>")
            .contains(&"non-void-html-element-start-tag-with-trailing-solidus")
    );
}

#[test]
fn image_becomes_img() {
    assert_eq!(body("<image src=a>"), "<img>\n  src=\"a\"\n");
}

#[test]
fn unknown_elements_nest_normally() {
    assert_eq!(
        body("<x-card a=b><foo>t</foo></x-card>"),
        "<x-card>\n  a=\"b\"\n  <foo>\n    \"t\"\n"
    );
}

#[test]
fn unmatched_end_tags_are_ignored() {
    assert_eq!(body("<div>a</span>b</div>"), "<div>\n  \"ab\"\n");
}

// ----- formatting elements ----------------------------------------------------

#[test]
fn adoption_agency_misnested_bold_paragraph() {
    assert_eq!(
        body("<b>1<p>2</b>3</p>"),
        "<b>\n  \"1\"\n<p>\n  <b>\n    \"2\"\n  \"3\"\n"
    );
}

#[test]
fn adoption_agency_a_inside_p() {
    assert_eq!(body("<a><p></a></p>"), "<a>\n<p>\n  <a>\n");
}

#[test]
fn formatting_elements_are_reconstructed() {
    assert_eq!(
        body("<p><b><i>x</p>y"),
        "<p>\n  <b>\n    <i>\n      \"x\"\n<b>\n  <i>\n    \"y\"\n"
    );
}

#[test]
fn misnested_inline_formatting() {
    assert_eq!(
        body("<b>a<i>b</b>c</i>"),
        "<b>\n  \"a\"\n  <i>\n    \"b\"\n<i>\n  \"c\"\n"
    );
}

#[test]
fn nested_anchor_closes_previous() {
    assert_eq!(
        body("<a href=1>x<a href=2>y"),
        "<a>\n  href=\"1\"\n  \"x\"\n<a>\n  href=\"2\"\n  \"y\"\n"
    );
}

#[test]
fn noahs_ark_limits_identical_formatting_entries() {
    // Four identical <b> are open; after </p> only three are reconstructed.
    assert_eq!(
        body("<p><b><b><b><b>x</p>y"),
        "<p>\n  <b>\n    <b>\n      <b>\n        <b>\n          \"x\"\n<b>\n  <b>\n    <b>\n      \"y\"\n"
    );
}

// ----- raw text, RCDATA and inert scripts ------------------------------------

#[test]
fn style_text_is_preserved_verbatim_and_not_visible() {
    let doc = parse("<style>p > a { content: \"&amp;</p>\" }</style><p>v").expect("accepted");
    let sheets = doc.style_sheets();
    assert_eq!(sheets.len(), 1);
    assert_eq!(sheets[0].1, "p > a { content: \"&amp;</p>\" }");
    assert_eq!(doc.visible_text(doc.body().expect("body")), "v");
    assert_eq!(doc.visible_text(doc.root()), "v");
}

#[test]
fn script_content_is_inert_text_outside_visible_flow() {
    let src = "<p>a<script>document.write('<b>x</b>'); if (1 < 2) {}</script>b</p>";
    let doc = parse(src).expect("accepted");
    let scripts = doc.scripts();
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0].1, "document.write('<b>x</b>'); if (1 < 2) {}");
    assert_eq!(doc.visible_text(doc.root()), "ab");
    // the markup inside the script never became elements
    assert!(doc.elements_by_name("b").is_empty());
}

#[test]
fn script_escape_comment_does_not_end_early() {
    let doc = parse("<script><!--<script>x</script>--></script><p>after").expect("accepted");
    assert_eq!(doc.scripts()[0].1, "<!--<script>x</script>-->");
    assert_eq!(doc.elements_by_name("p").len(), 1);
}

#[test]
fn unterminated_script_or_style_runs_to_eof_as_text() {
    let doc = parse("<p>a<script>never <p>closed").expect("accepted");
    assert_eq!(doc.scripts()[0].1, "never <p>closed");
    assert_eq!(doc.elements_by_name("p").len(), 1);
    assert!(
        doc.diagnostics()
            .iter()
            .any(|d| d.code == "eof-in-element-text")
    );
}

#[test]
fn title_and_textarea_decode_references_but_not_tags() {
    let doc = parse("<title>A &amp; <b>B</b></title><textarea>\n<i>x</i> &lt;</textarea>")
        .expect("accepted");
    let title = doc.elements_by_name("title")[0];
    assert_eq!(doc.text_content(title), "A & <b>B</b>");
    let ta = doc.elements_by_name("textarea")[0];
    assert_eq!(doc.text_content(ta), "<i>x</i> <", "first newline dropped");
    assert!(doc.elements_by_name("b").is_empty());
}

#[test]
fn pre_drops_one_leading_newline() {
    assert_eq!(body("<pre>\n\nx</pre>"), "<pre>\n  \"\\nx\"\n");
}

#[test]
fn plaintext_swallows_the_rest() {
    assert_eq!(
        body("<plaintext></plaintext><b>"),
        "<plaintext>\n  \"</plaintext><b>\"\n"
    );
}

#[test]
fn noscript_content_is_markup_because_scripting_is_disabled() {
    assert_eq!(
        body("<body><noscript><p>no js</p></noscript>"),
        "<noscript>\n  <p>\n    \"no js\"\n"
    );
    // in head, only head content may stay inside noscript; <p> ends it
    assert_eq!(
        full("<noscript><link rel=x><p>a"),
        "#document\n| <html>\n|   <head>\n|     <noscript>\n|       <link>\n|         rel=\"x\"\n|   <body>\n|     <p>\n|       \"a\"\n"
    );
}

// ----- whitespace, text and references -----------------------------------------

#[test]
fn whitespace_is_preserved_in_text_nodes() {
    assert_eq!(body("<p>  a \n\t b  </p>"), "<p>\n  \"  a \\n\\t b  \"\n");
}

#[test]
fn newlines_are_normalized() {
    let doc = parse("<p>a\r\nb\rc\n</p>").expect("accepted");
    assert_eq!(doc.visible_text(doc.root()), "a\nb\nc\n");
}

#[test]
fn adjacent_text_merges_into_one_node() {
    let doc = parse("<p>a&amp;b<!---->c</p>").expect("accepted");
    let p = doc.elements_by_name("p")[0];
    let kinds: Vec<_> = doc
        .children(p)
        .map(|n| match n.data() {
            NodeData::Text(t) => format!("T:{t}"),
            NodeData::Comment(c) => format!("C:{c}"),
            _ => "?".into(),
        })
        .collect();
    assert_eq!(kinds, vec!["T:a&b", "C:", "T:c"]);
}

#[test]
fn character_references_in_text_and_attributes() {
    let doc = parse("<p title='&quot;x&quot; &copy=1'>&lt;b&gt; &#x41;&#66; &euro;&nbsp;</p>")
        .expect("accepted");
    let p = doc.elements_by_name("p")[0];
    assert_eq!(doc.node(p).attr("title"), Some("\"x\" &copy=1"));
    assert_eq!(doc.text_content(p), "<b> AB €\u{A0}");
}

#[test]
fn null_bytes_are_dropped_from_text() {
    let doc = parse("<p>a\0b</p>").expect("accepted");
    assert_eq!(doc.visible_text(doc.root()), "ab");
}

// ----- tables ---------------------------------------------------------------------

#[test]
fn table_gets_implied_tbody() {
    assert_eq!(
        body("<table><tr><td>1<td>2<tr><th>3</table>"),
        "<table>\n  <tbody>\n    <tr>\n      <td>\n        \"1\"\n      <td>\n        \"2\"\n    <tr>\n      <th>\n        \"3\"\n"
    );
}

#[test]
fn text_in_table_is_foster_parented() {
    assert_eq!(
        body("<table>x<tr><td>y</td></tr>z</table>"),
        "\"xz\"\n<table>\n  <tbody>\n    <tr>\n      <td>\n        \"y\"\n"
    );
}

#[test]
fn elements_in_table_are_foster_parented() {
    assert_eq!(
        body("<table><div>a</div><tr><td>b</table>"),
        "<div>\n  \"a\"\n<table>\n  <tbody>\n    <tr>\n      <td>\n        \"b\"\n"
    );
}

#[test]
fn table_caption_colgroup_and_sections() {
    assert_eq!(
        body("<table><caption>c</caption><col><thead><tr><th>h<tbody><tr><td>d</table>"),
        "<table>\n  <caption>\n    \"c\"\n  <colgroup>\n    <col>\n  <thead>\n    <tr>\n      <th>\n        \"h\"\n  <tbody>\n    <tr>\n      <td>\n        \"d\"\n"
    );
}

#[test]
fn table_closes_paragraph_in_standards_mode_only() {
    assert_eq!(
        body("<!doctype html><p>a<table></table>"),
        "<p>\n  \"a\"\n<table>\n"
    );
    assert_eq!(body("<p>a<table></table>"), "<p>\n  \"a\"\n  <table>\n");
}

#[test]
fn whitespace_in_table_stays_in_table() {
    assert_eq!(
        body("<table> <tr> <td>x</td> </tr> </table>"),
        "<table>\n  \" \"\n  <tbody>\n    <tr>\n      \" \"\n      <td>\n        \"x\"\n      \" \"\n    \" \"\n"
    );
}

#[test]
fn nested_table_in_cell() {
    assert_eq!(
        body("<table><td><table><td>i</table>o</table>"),
        "<table>\n  <tbody>\n    <tr>\n      <td>\n        <table>\n          <tbody>\n            <tr>\n              <td>\n                \"i\"\n        \"o\"\n"
    );
}

// ----- foreign content ---------------------------------------------------------------

#[test]
fn svg_elements_self_close_and_adjust_case() {
    assert_eq!(
        body("<svg viewbox='0 0 1 1'><path d=M0/><foreignobject><p>x</p></foreignobject></svg>"),
        "<svg svg>\n  viewBox=\"0 0 1 1\"\n  <svg path>\n    d=\"M0/\"\n    <svg foreignObject>\n      <p>\n        \"x\"\n"
    );
    assert_eq!(
        body("<svg><circle r='1'/><rect/></svg>"),
        "<svg svg>\n  <svg circle>\n    r=\"1\"\n  <svg rect>\n"
    );
}

#[test]
fn html_tag_breaks_out_of_svg() {
    assert_eq!(
        body("<svg><g><p>out"),
        "<svg svg>\n  <svg g>\n<p>\n  \"out\"\n"
    );
}

#[test]
fn mathml_text_integration_point_accepts_html() {
    assert_eq!(
        body("<math><mi><b>x</b></mi></math>"),
        "<math math>\n  <math mi>\n    <b>\n      \"x\"\n"
    );
}

#[test]
fn cdata_in_svg_is_text() {
    assert_eq!(body("<svg><![CDATA[a<b]]></svg>"), "<svg svg>\n  \"a<b\"\n");
}

// ----- frameset and template -------------------------------------------------------------

#[test]
fn frameset_is_reported_as_unsupported() {
    let doc = parse("<frameset><frame></frameset>").expect("accepted");
    assert!(
        doc.diagnostics()
            .iter()
            .any(|d| d.code == "frameset-unsupported")
    );
}

#[test]
fn template_content_is_kept_inline_and_invisible() {
    let doc = parse("<template><p>t</p></template><p>v</p>").expect("accepted");
    assert_eq!(doc.visible_text(doc.root()), "v");
    assert_eq!(doc.elements_by_name("p").len(), 2);
    assert!(
        doc.diagnostics()
            .iter()
            .any(|d| d.code == "template-contents-inline")
    );
}

// ----- inspection API ----------------------------------------------------------------------

#[test]
fn node_ids_navigation_and_dump_ids() {
    let doc = parse("<div id=x><span>a</span>b</div>").expect("accepted");
    let div = doc.element_by_id("x").expect("div");
    let span = doc.node(div).first_child().expect("span");
    assert_eq!(span.element_name(), Some("span"));
    assert_eq!(span.parent().map(|p| p.id()), Some(div));
    assert_eq!(span.next_sibling().and_then(|n| n.text()), Some("b"));
    assert_eq!(
        span.next_sibling()
            .and_then(|n| n.prev_sibling())
            .map(|n| n.id()),
        Some(span.id())
    );
    assert_eq!(doc.node(div).child_count(), 2);
    let dump = doc.debug_dump_with(&DumpOptions { node_ids: true });
    assert!(dump.contains(&format!("<div> {div}")), "{dump}");
    let order: Vec<_> = doc.descendants(div).map(|n| n.id().index()).collect();
    assert_eq!(order.len(), 4);
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "creation order == document order here"
    );
}

#[test]
fn doctype_is_never_visible_text() {
    let doc = parse("<!doctype html><p>x").expect("accepted");
    assert_eq!(doc.doctype().map(|d| d.name.as_str()), Some("html"));
    assert_eq!(doc.visible_text(doc.root()), "x");
    assert_eq!(doc.text_content(doc.root()), "x");
}

#[test]
fn html_serialization_round_trips_valid_documents() {
    let src = "<!DOCTYPE html><html><head><title>a &amp; b</title><style>p>a{}</style></head><body><p class=\"x\" title=\"&quot;q&quot;\">t&lt;<br>&nbsp;<span>s</span></p><pre>\n\nkeep</pre></body></html>";
    let doc = parse(src).expect("accepted");
    let html = doc.to_html();
    assert_eq!(
        html,
        "<!DOCTYPE html><html><head><title>a &amp; b</title><style>p>a{}</style></head><body><p class=\"x\" title=\"&quot;q&quot;\">t&lt;<br>&nbsp;<span>s</span></p><pre>\n\nkeep</pre></body></html>"
    );
    let again = parse(&html).expect("accepted");
    assert_eq!(again.debug_dump(), doc.debug_dump());
}

#[test]
fn debug_dump_escapes_controls_and_bidi_overrides() {
    let doc = parse("<p title=\"a\u{202E}b\">x\u{1}y\"z\\</p>").expect("accepted");
    let dump = doc.debug_dump();
    assert!(dump.contains("title=\"a\\u{202E}b\""), "{dump}");
    assert!(dump.contains("\"x\\u{0001}y\\\"z\\\\\""), "{dump}");
}
