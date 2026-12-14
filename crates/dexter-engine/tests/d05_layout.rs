//! D05: block and inline layout with deterministic metrics.

use dexter_engine::{
    BoxTree, FontMetrics, LU_PER_PX, LayoutError, LayoutLimits, Lu, Page, RenderLimits,
    compute_styles, parse,
};

const PX: i32 = LU_PER_PX;
const BASE: &str = "<style>body { margin: 0; font-size: 16px; line-height: 16px }</style>";

fn page(body: &str) -> Page {
    Page::parse(&format!("{BASE}{body}")).unwrap()
}

fn lines(body: &str, w: u32) -> Vec<String> {
    let mut p = page(body);
    p.layout(w, 600)
        .unwrap()
        .line_infos()
        .into_iter()
        .map(|l| l.text)
        .collect()
}

/// Border box of element `id` in CSS px (l, t, r, b), exact in layout units / 64.
fn rect(p: &mut Page, w: u32, id: &str) -> (f64, f64, f64, f64) {
    let n = p
        .document()
        .element_by_id(id)
        .unwrap_or_else(|| panic!("#{id}"));
    let l = p.layout(w, 600).unwrap();
    let b = l
        .box_of(n)
        .unwrap_or_else(|| panic!("box #{id}"))
        .border_box;
    let f = |v: Lu| f64::from(v) / f64::from(PX);
    (f(b.x), f(b.y), f(b.right()), f(b.bottom()))
}

#[test]
fn margins_collapse_between_siblings_and_through_parents() {
    let mut p = page(
        "<style>p { margin: 10px 0 } #b { margin-top: 20px }</style><p id=a>x</p><p id=b>y</p>",
    );
    assert_eq!(
        rect(&mut p, 200, "a").1,
        10.0,
        "p margin collapses through body; html keeps it"
    );
    assert_eq!(
        rect(&mut p, 200, "b").1,
        46.0,
        "max(10, 20) between siblings"
    );
    assert_eq!(p.layout(200, 600).unwrap().document_height(), 72 * PX);

    // Through an empty block.
    let mut p = page(
        "<style>p { margin: 10px 0 }</style><p id=a>x</p><div id=e style='margin: 30px 0'></div><p id=b>y</p>",
    );
    assert_eq!(rect(&mut p, 200, "b").1, 56.0);
    // Negative margins add.
    let mut p = page(
        "<style>p { margin: 10px 0 } #b { margin-top: -5px }</style><p id=a>x</p><p id=b>y</p>",
    );
    assert_eq!(rect(&mut p, 200, "b").1, 31.0);
    // Padding stops parent-child collapsing, so does overflow.
    let mut p = page(
        "<style>p { margin: 10px 0 }</style><div id=d style='padding-top: 1px'><p id=a>x</p></div>",
    );
    assert_eq!(rect(&mut p, 200, "d").1, 0.0);
    assert_eq!(rect(&mut p, 200, "a").1, 11.0);
    let mut p = page(
        "<style>p { margin: 10px 0 }</style><div id=d style='overflow: hidden'><p id=a>x</p></div>",
    );
    assert_eq!(rect(&mut p, 200, "d").1, 0.0);
    assert_eq!(rect(&mut p, 200, "d").3, 36.0);
    assert_eq!(rect(&mut p, 200, "a").1, 10.0);
}

#[test]
fn block_widths_auto_margins_and_constraints() {
    let mut p = page(
        "<div id=c style='width: 100px; margin: 0 auto'></div>
         <div id=o style='width: 100px; margin-left: 30px; margin-right: 30px'></div>
         <div id=w style='width: 300px'></div>
         <div id=mx style='max-width: 120px'></div>
         <div id=mn style='width: 50%; min-width: 150px'></div>
         <div id=bb style='width: 100px; padding: 10px; border: 5px solid; box-sizing: border-box'></div>
         <div id=cb style='width: 100px; padding: 10px; border: 5px solid'></div>
         <div id=neg style='margin-left: -20px'></div>
         <div id=pc style='width: 25%; margin-left: 10%'></div>",
    );
    assert_eq!(rect(&mut p, 200, "c"), (50.0, 0.0, 150.0, 0.0));
    assert_eq!(rect(&mut p, 200, "o").0, 30.0);
    assert_eq!(
        rect(&mut p, 200, "o").2,
        130.0,
        "over-constrained: margin-right yields"
    );
    assert_eq!(rect(&mut p, 200, "w").2, 300.0);
    assert_eq!(rect(&mut p, 200, "mx").2, 120.0);
    assert_eq!(rect(&mut p, 200, "mn").2, 150.0);
    let bb = rect(&mut p, 200, "bb");
    assert_eq!(bb.2 - bb.0, 100.0);
    assert_eq!(
        bb.3 - bb.1,
        30.0,
        "border-box: height auto = padding + border"
    );
    let cb = rect(&mut p, 200, "cb");
    assert_eq!(cb.2 - cb.0, 130.0);
    assert_eq!(rect(&mut p, 200, "neg"), (-20.0, 60.0, 200.0, 60.0));
    assert_eq!(rect(&mut p, 200, "pc"), (20.0, 60.0, 70.0, 60.0));
    let l = p.layout(200, 600).unwrap();
    assert_eq!(
        l.document_width(),
        300 * PX,
        "overflowing width is in the extent"
    );
}

#[test]
fn heights_percentages_min_max_and_the_root() {
    let mut p = page(
        "<div style='height: 50px'><div id=i style='height: 50%'></div></div>
         <div><div id=j style='height: 50%'>x</div></div>
         <div id=mn style='min-height: 40px'>x</div>
         <div id=mx style='max-height: 10px'>x</div>",
    );
    let i = rect(&mut p, 200, "i");
    assert_eq!(i.3 - i.1, 25.0);
    let j = rect(&mut p, 200, "j");
    assert_eq!(
        j.3 - j.1,
        16.0,
        "percentage of an auto height behaves as auto"
    );
    let mn = rect(&mut p, 200, "mn");
    assert_eq!(mn.3 - mn.1, 40.0);
    let mx = rect(&mut p, 200, "mx");
    assert_eq!(mx.3 - mx.1, 10.0);
    let l = p.layout(200, 600).unwrap();
    assert_eq!(
        l.document_height(),
        (mx.1 as i32 + 16) * PX,
        "overflowing line extends the document"
    );
    let mut p = Page::parse("<style>html { height: 100% } body { margin: 0 }</style>").unwrap();
    let l = p.layout(100, 300).unwrap();
    assert_eq!(l.boxes()[0].border_box.h, 300 * PX);
    assert_eq!(l.max_scroll_y(), 0);
}

#[test]
fn line_breaking_white_space_and_breaks() {
    assert_eq!(lines("<p>one<br>two</p>", 200), ["one", "two"]);
    assert_eq!(lines("<p>a<br><br>b</p>", 200), ["a", "", "b"]);
    assert_eq!(lines("<p>a<br></p>", 200), ["a"]);
    assert_eq!(
        lines("<p style='white-space: nowrap'>one two three four</p>", 64),
        ["one two three four"]
    );
    assert_eq!(
        lines("<pre style='margin:0'>a  b\n  c</pre>", 200),
        ["a  b", "  c"]
    );
    let pw = lines("<p style='white-space: pre-wrap'>a  b  c</p>", 40);
    assert_eq!(pw.len(), 2);
    assert_eq!(pw[0].trim_end(), "a  b");
    assert_eq!(pw[1], "c");
    assert_eq!(
        lines("<p style='white-space: pre-line'>a   b\n   c</p>", 200),
        ["a b", "c"]
    );
    assert_eq!(lines("<p>a <span> b</span> </p>", 200), ["a b"]);
    assert_eq!(
        lines("<p>\n  lead   and\ttrail  \n</p>", 200),
        ["lead and trail"]
    );
    assert_eq!(
        lines("<p>abcdefghij k</p>", 40),
        ["abcdefghij", "k"],
        "a long word overflows alone"
    );
    assert_eq!(
        lines("<p>one&nbsp;two three</p>", 64),
        ["one\u{a0}two", "three"],
        "no break at a no-break space"
    );
    assert_eq!(
        lines("<p>foo<b>bar</b> baz</p>", 48),
        ["foobar", "baz"],
        "no break between elements without a space"
    );
    // Tabs in pre advance to the next multiple of 8 spaces.
    let mut p = page("<pre style='margin:0'>a\tb</pre>");
    let l = p.layout(400, 600).unwrap();
    assert_eq!(l.lines()[0].content_width, 9 * 8 * PX);
}

#[test]
fn text_alignment_and_justification() {
    let mut p = page("<p style='text-align: center'>ab</p><p style='text-align: right'>ab</p>");
    let infos = p.layout(100, 600).unwrap().line_infos();
    assert_eq!(infos[0].left_px, 42.0);
    assert_eq!(infos[1].left_px, 84.0);
    let mut p = page("<p style='text-align: justify'>aa bb cc dd</p>");
    let l = p.layout(72, 600).unwrap();
    assert_eq!(l.lines()[0].content_width, 64 * PX);
    let f = &l.fragments()[l.lines()[0].fragments.start as usize];
    assert_eq!(f.width, 72 * PX, "8px spread over two spaces");
    let last = &l.fragments()[l.lines()[1].fragments.start as usize];
    assert_eq!(last.width, 16 * PX, "last line not justified");
}

#[test]
fn inline_edges_decorations_and_mixed_sizes() {
    let mut p = page("<p>a<span style='padding: 0 8px; background-color: #00ff00'>b</span>c</p>");
    let l = p.layout(200, 600).unwrap();
    assert_eq!(l.lines()[0].content_width, 40 * PX);
    assert_eq!(l.decorations().len(), 1);
    let d = l.decorations()[0].rect;
    assert_eq!((d.x, d.w), (8 * PX, 24 * PX));
    assert_eq!(l.line_text(&l.lines()[0]), "abc");
    // A larger inline font makes the line taller (half-leading model).
    let mut p = page("<p>a<span style='font-size: 32px; line-height: 32px'>B</span></p>");
    let l = p.layout(200, 600).unwrap();
    assert_eq!(l.lines()[0].rect.h, 32 * PX);
    let a_frag = &l.fragments()[0];
    let b_frag = &l.fragments()[1];
    assert_eq!(a_frag.y, b_frag.y, "shared baseline");
    assert_eq!(
        a_frag.y - l.lines()[0].rect.y,
        1638,
        "baseline = ascent of the 32px box (4/5 em) below the line top"
    );
    // Decorations split across lines keep left/right borders on the ends.
    let mut p = page("<p><span style='border: 2px solid'>aa bb</span></p>");
    let l = p.layout(24, 600).unwrap();
    assert_eq!(l.decorations().len(), 2);
    assert_eq!(l.decorations()[0].border, [2 * PX, 0, 2 * PX, 2 * PX]);
    assert_eq!(l.decorations()[1].border, [2 * PX, 2 * PX, 2 * PX, 0]);
}

#[test]
fn impossible_and_extreme_dimensions() {
    assert_eq!(
        lines("<p>one two</p>", 0),
        ["one", "two"],
        "zero width: one word per line"
    );
    let mut p = page("<p>x</p>");
    assert!(matches!(
        p.layout(2_000_000, 100),
        Err(LayoutError::ViewportTooLarge { .. })
    ));
    assert!(matches!(
        p.layout(u32::MAX, u32::MAX),
        Err(LayoutError::ViewportTooLarge { .. })
    ));
    assert!(p.layout(240, 0).is_ok(), "zero height is a valid layout");
    // Huge CSS values are clamped, never overflow.
    let mut p =
        page("<div style='width: 1e30px; height: 1e30px; margin-top: -1e30px'>x</div><p>after</p>");
    let l = p.layout(200, 100).unwrap();
    assert!(l.document_height() >= 0);
    assert_eq!(l.line_infos().last().unwrap().text, "after");
    let mut f = dexter_engine::Frame::new();
    p.render(100, 100, i64::MAX, &mut f).unwrap();
    // Negative margin pulls content above the page; nothing panics.
    let mut p = page("<p style='margin-top: -50px'>up</p>");
    let l = p.layout(100, 100).unwrap();
    assert_eq!(l.lines()[0].rect.y, -50 * PX);
}

#[test]
fn r08_positions_near_one_million_px_keep_their_precision() {
    let mut p = page("<div style='height: 1048575.5px'></div><p style='margin:0'>x</p>");
    let l = p.layout(100, 100).unwrap();
    assert_eq!(l.line_infos()[0].top_px, 1_048_575.5);
    let mut p = page("<div style='height: 1048576.015625px'></div><p style='margin:0'>x</p>");
    let l = p.layout(100, 100).unwrap();
    assert_eq!(
        l.line_infos()[0].top_px,
        1_048_576.015625,
        "1/64 px resolution"
    );
    assert_eq!(l.max_scroll_y(), 1_048_577 - 100 + 16);
}

#[test]
fn r09_nesting_is_laid_out_once_per_box_and_depth_is_bounded() {
    for n in [8usize, 16, 32] {
        let html = format!(
            "{}x{}",
            "<div style='padding-left: 1px'>".repeat(n),
            "</div>".repeat(n)
        );
        let mut p = page(&html);
        let l = p.layout(200, 100).unwrap();
        assert_eq!(l.boxes().len(), n + 2);
        assert_eq!(l.block_layout_count(), l.boxes().len(), "one visit per box");
        assert_eq!(l.line_infos()[0].left_px, n as f64);
    }
    // Deeper than the layout limit: bounded, reported, no stack overflow.
    let n = 3000;
    let html = format!("{}x{}", "<div>".repeat(n), "</div>".repeat(n));
    let doc = dexter_engine::parse_with(
        &format!("{BASE}{html}"),
        &dexter_engine::ParseOptions {
            limits: dexter_engine::ParseLimits {
                max_depth: 10_000,
                ..Default::default()
            },
        },
    )
    .unwrap();
    let mut p = Page::new(doc);
    let l = p.layout(200, 100).unwrap();
    assert!(l.boxes().len() <= 513);
    assert!(
        p.diagnostics()
            .iter()
            .any(|d| d.code == "layout-depth-limit")
    );
    // Deep inline nesting too.
    let html = format!("<p>{}x{}</p>", "<span>".repeat(400), "</span>".repeat(400));
    let mut p = page(&html);
    let _ = p.layout(200, 100).unwrap();
}

/// A mock shaper: "fi" is one 8px glyph, every other character 8px.
struct Ligatures;
impl FontMetrics for Ligatures {
    fn advance(&self, text: &str, font_size: Lu, _bold: bool) -> Lu {
        let n = text.chars().count() - text.matches("fi").count();
        n as Lu * (font_size / 2)
    }
}

#[test]
fn r10_layout_uses_run_advances_and_keeps_logical_text() {
    let doc = parse(&format!("{BASE}<p>fifi fish</p>")).unwrap();
    let mut p = Page::with(doc, Box::new(Ligatures), RenderLimits::default());
    let l = p.layout(200, 100).unwrap();
    assert_eq!(l.lines()[0].content_width, 48 * PX);
    assert_eq!(l.line_text(&l.lines()[0]), "fifi fish");
    let l = p.layout(40, 100).unwrap();
    assert_eq!(
        l.line_infos()
            .iter()
            .map(|i| i.text.clone())
            .collect::<Vec<_>>(),
        ["fifi", "fish"]
    );
    // The same text with per-character metrics needs 72px.
    let mut q = page("<p>fifi fish</p>");
    assert_eq!(
        q.layout(200, 100).unwrap().lines()[0].content_width,
        72 * PX
    );
}

#[test]
fn changed_text_and_css_change_the_layout() {
    let acc = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/acceptance/standards.html"),
    )
    .unwrap();
    let changed = acc.replace(
        "one two three four five six seven eight",
        "alpha beta gamma delta",
    );
    let mut p = Page::parse(&changed).unwrap();
    let got: Vec<String> = p
        .layout(128, 120)
        .unwrap()
        .line_infos()
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(got, ["alpha beta", "gamma delta"]);
    let changed = acc.replace("padding: 16px", "padding: 8px");
    let mut p = Page::parse(&changed).unwrap();
    let got: Vec<String> = p
        .layout(128, 120)
        .unwrap()
        .line_infos()
        .into_iter()
        .map(|l| l.text)
        .collect();
    // 112 px = 14 characters.
    assert_eq!(got, ["one two three", "four five six", "seven eight"]);
    let changed = acc.replace(
        "font-size: 16px; line-height: 16px",
        "font-size: 32px; line-height: 40px",
    );
    let mut p = Page::parse(&changed).unwrap();
    let infos = p.layout(240, 120).unwrap().line_infos();
    // 208 px at 16 px per character = 13 characters per line.
    assert_eq!(infos[0].text, "one two three");
    assert_eq!(infos[0].height_px, 40.0);
}

#[test]
fn display_values_and_unrendered_content() {
    assert_eq!(
        lines("<p>a<span style='display:none'>b</span>c</p>", 200),
        ["ac"]
    );
    assert_eq!(
        lines("<div style='display: contents'><p>in</p></div>", 200),
        ["in"]
    );
    assert_eq!(
        lines("<p>a <span style='display:inline-block'>b</span></p>", 200),
        ["a b"]
    );
    assert_eq!(
        lines("<table><tr><td>c1</td><td>c2</td></tr></table>", 200),
        ["c1", "c2"]
    );
    let mut p = page(
        "<p>a<img src=x.png>b<svg><text>no</text></svg></p><script>s</script><style>p{}</style>",
    );
    let got: Vec<String> = p
        .layout(200, 100)
        .unwrap()
        .line_infos()
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert_eq!(got, ["ab"]);
    let codes: Vec<&str> = p.diagnostics().iter().map(|d| d.code).collect();
    assert!(codes.contains(&"replaced-element-unsupported"));
    assert!(codes.contains(&"foreign-content-not-rendered"));
    // Block inside inline: the inline is laid out as a block.
    assert_eq!(lines("<span>a<div>b</div>c</span>", 200), ["a", "b", "c"]);
}

#[test]
fn malformed_empty_and_unicode_pages() {
    let mut p = Page::parse("").unwrap();
    let l = p.layout(100, 100).unwrap();
    assert!(l.lines().is_empty());
    assert_eq!(
        l.document_height(),
        8 * PX,
        "the body's collapsed 8px margin"
    );
    assert_eq!(
        lines("<p>one<p>two<div>three", 200),
        ["one", "two", "three"]
    );
    // Urdu: logical order, 8px per character, no bidi or shaping yet.
    let mut p = page("<p>Hi پاکستان!</p>");
    let l = p.layout(200, 100).unwrap();
    assert_eq!(l.line_text(&l.lines()[0]), "Hi پاکستان!");
    assert_eq!(l.lines()[0].content_width, 11 * 8 * PX);
}

#[test]
fn overflow_extent_and_clipping_boxes() {
    let mut p = page("<div style='height: 10px'><p style='margin:0; height: 100px'>x</p></div>");
    assert_eq!(p.layout(100, 50).unwrap().document_height(), 100 * PX);
    let mut p = page(
        "<div style='height: 10px; overflow: hidden'><p style='margin:0; height: 100px'>x</p></div>",
    );
    let l = p.layout(100, 50).unwrap();
    assert_eq!(l.document_height(), 10 * PX);
    assert!(l.boxes().iter().any(|b| b.clips));
}

#[test]
fn layout_is_deterministic_and_reuses_the_box_tree() {
    let html = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/article.html"),
    )
    .unwrap();
    let doc = parse(&html).unwrap();
    let styles = compute_styles(&doc);
    let m = dexter_engine::MonoMetrics;
    let tree = BoxTree::build(&doc, &styles, &m);
    let a = tree
        .layout(&styles, &m, 333, 200, &LayoutLimits::default())
        .unwrap();
    let _ = tree
        .layout(&styles, &m, 120, 200, &LayoutLimits::default())
        .unwrap();
    let b = tree
        .layout(&styles, &m, 333, 200, &LayoutLimits::default())
        .unwrap();
    assert_eq!(a.line_infos(), b.line_infos());
    assert_eq!(a.document_height(), b.document_height());
    for (x, y) in a.boxes().iter().zip(b.boxes()) {
        assert_eq!(x.border_box, y.border_box);
    }
}
