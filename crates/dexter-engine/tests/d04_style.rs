//! D04: embedded CSS, selector matching, cascade and computed values.

use dexter_engine::{
    BorderStyle, ComputedStyle, Display, LU_PER_PX, LineHeight, Overflow, Rgba, Severity, Size,
    StyleLimits, Styles, TextAlign, WhiteSpace, compute_styles, compute_styles_with, parse,
};

const PX: i32 = LU_PER_PX;

fn rgb(hex: u32) -> Rgba {
    Rgba {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
        a: 255,
    }
}

/// Styles of the element with id `id`.
fn style(html: &str, id: &str) -> ComputedStyle {
    let doc = parse(html).unwrap();
    let styles = compute_styles(&doc);
    let n = doc.element_by_id(id).unwrap_or_else(|| panic!("#{id}"));
    styles.get(n).unwrap().clone()
}

fn styles(html: &str) -> (dexter_engine::Document, Styles) {
    let doc = parse(html).unwrap();
    let s = compute_styles(&doc);
    (doc, s)
}

fn codes(s: &Styles) -> Vec<&'static str> {
    s.diagnostics().iter().map(|d| d.code).collect()
}

#[test]
fn acceptance_class_beats_later_type_rule() {
    let html = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/acceptance/standards.html"),
    )
    .unwrap();
    let (doc, s) = styles(&html);
    let div = doc.elements_by_name("div")[0];
    let p = doc.elements_by_name("p")[0];
    let body = doc.body().unwrap();
    assert_eq!(s.get(div).unwrap().background_color, rgb(0x106a55));
    assert_eq!(s.get(div).unwrap().height, Size::Length(16 * PX));
    assert_eq!(
        s.get(p).unwrap().color,
        rgb(0x142332),
        "inherited from body"
    );
    assert_eq!(s.get(p).unwrap().margin, [Size::Length(0); 4]);
    let b = s.get(body).unwrap();
    assert_eq!(b.padding, [Size::Length(16 * PX); 4]);
    assert_eq!(
        b.margin,
        [Size::Length(0); 4],
        "author margin beats the UA 8px"
    );
    assert_eq!(b.line_height, LineHeight::Length(16 * PX));
    assert_eq!(b.font_size, 16 * PX);
    assert!(codes(&s).is_empty(), "{:?}", s.diagnostics());
}

#[test]
fn specificity_order_and_importance() {
    let css = "<style>
        #x { color: #000001 }
        .c { color: #000002 }
        p { color: #000003 }
        p.c { background-color: #000004 }
        .c { background-color: #000005 }
        p { width: 10px !important }
        #x { width: 20px }
        .d { height: 1px } .d { height: 2px }
        </style>";
    let s = style(&format!("{css}<p id=x class='c d'>t</p>"), "x");
    assert_eq!(s.color, rgb(1), "id beats class and type");
    assert_eq!(s.background_color, rgb(4), "p.c (0,1,1) beats .c (0,1,0)");
    assert_eq!(
        s.width,
        Size::Length(10 * PX),
        "!important beats a higher specificity"
    );
    assert_eq!(
        s.height,
        Size::Length(2 * PX),
        "later rule wins at equal specificity"
    );
}

#[test]
fn inline_style_and_important_interaction() {
    let css = "<style>#x { color: red } #y { color: red !important }</style>";
    let s = style(&format!("{css}<p id=x style='color: #0000ff'>t</p>"), "x");
    assert_eq!(s.color, rgb(0x0000ff), "style attribute beats an id rule");
    let s = style(&format!("{css}<p id=y style='color: #0000ff'>t</p>"), "y");
    assert_eq!(
        s.color,
        rgb(0xff0000),
        "author !important beats normal inline"
    );
    let s = style(
        &format!("{css}<p id=y style='color: #0000ff !important'>t</p>"),
        "y",
    );
    assert_eq!(s.color, rgb(0x0000ff), "inline !important wins");
}

#[test]
fn r05_parent_color_change_per_child() {
    // Two similar children; only one parent changes colour.
    let html =
        "<style>.a { color: #111111 } .b { color: #222222 } span { font-weight: bold }</style>
        <div class=a><span id=s1>x</span></div><div class=b><span id=s2>x</span></div>";
    let (doc, s) = styles(html);
    let s1 = s.get(doc.element_by_id("s1").unwrap()).unwrap();
    let s2 = s.get(doc.element_by_id("s2").unwrap()).unwrap();
    assert_eq!(s1.color, rgb(0x111111));
    assert_eq!(s2.color, rgb(0x222222));
    assert!(s1.is_bold() && s2.is_bold());
    // Identical computed styles are shared.
    let html2 = "<p id=a>1</p><p id=b>2</p>";
    let (doc, s) = styles(html2);
    assert_eq!(
        s.index(doc.element_by_id("a").unwrap()),
        s.index(doc.element_by_id("b").unwrap())
    );
}

#[test]
fn r06_invalid_declaration_between_valid_ones() {
    let s = style(
        "<style>p { color: #010203; width: banana; height: 5px; margin: 1px 2px 3px 4px 5px; padding-left: 7px }</style><p id=p>t</p>",
        "p",
    );
    assert_eq!(s.color, rgb(0x010203));
    assert_eq!(s.height, Size::Length(5 * PX));
    assert_eq!(s.width, Size::Auto);
    assert_eq!(
        s.margin,
        [
            Size::Length(16 * PX),
            Size::Length(0),
            Size::Length(16 * PX),
            Size::Length(0)
        ],
        "5-value margin dropped, the UA 1em 0 stays"
    );
    assert_eq!(s.padding[3], Size::Length(7 * PX));
    let (_, st) = styles("<style>p { color: #010203; width: banana; height: 5px }</style><p>t</p>");
    assert_eq!(codes(&st), vec!["css-invalid-value"]);
    let d = &st.diagnostics()[0];
    assert_eq!(
        (d.line, d.column),
        (1, 21),
        "position of `width` in the sheet"
    );
    assert!(d.detail.contains("width: banana"), "{}", d.detail);
}

#[test]
fn unsupported_property_next_to_a_valid_one() {
    let (doc, s) =
        styles("<style>p { float: left; color: #00ff00; transform: rotate(1deg) }</style><p>t</p>");
    let p = doc.elements_by_name("p")[0];
    assert_eq!(s.get(p).unwrap().color, rgb(0x00ff00));
    assert_eq!(
        codes(&s),
        vec!["css-unsupported-property", "css-unsupported-property"]
    );
    assert!(
        s.diagnostics()
            .iter()
            .all(|d| d.severity == Severity::Unsupported)
    );
}

#[test]
fn inheritance_and_initial_values() {
    let html = "<style>
        div { color: #123456; font-size: 20px; line-height: 1.5; text-align: center;
              white-space: pre; background-color: #abcdef; padding: 3px; border: 2px solid; width: 50px }
        </style><div><span id=s>t</span><p id=p>t</p></div>";
    let s = style(html, "s");
    assert_eq!(s.color, rgb(0x123456));
    assert_eq!(s.font_size, 20 * PX);
    assert_eq!(s.line_height, LineHeight::Number(1536));
    assert_eq!(s.text_align, TextAlign::Center);
    assert_eq!(s.white_space, WhiteSpace::Pre);
    assert_eq!(s.background_color, Rgba::TRANSPARENT, "not inherited");
    assert_eq!(s.padding, [Size::Length(0); 4]);
    assert_eq!(s.border_width, [0; 4]);
    assert_eq!(s.width, Size::Auto);
    assert_eq!(s.display, Display::Inline);
    let p = style(html, "p");
    assert_eq!(p.display, Display::Block);
    assert_eq!(
        p.margin[0],
        Size::Length(20 * PX),
        "UA 1em uses the inherited 20px"
    );
}

#[test]
fn wide_keywords() {
    let html = "<style>
        div { color: #ff0000; padding: 4px; border-color: #00ff00 }
        #a { color: initial; padding: inherit }
        #b { color: unset; padding: unset }
        #c { border-color: inherit; border-style: solid }
        #d { display: initial }
        </style><div><p id=a>t</p><p id=b>t</p><p id=c>t</p><p id=d>t</p></div>";
    let a = style(html, "a");
    assert_eq!(a.color, Rgba::BLACK);
    assert_eq!(a.padding, [Size::Length(4 * PX); 4]);
    let b = style(html, "b");
    assert_eq!(b.color, rgb(0xff0000), "unset inherits colour");
    assert_eq!(b.padding, [Size::Length(0); 4], "unset resets padding");
    let c = style(html, "c");
    assert_eq!(c.border_color, [rgb(0x00ff00); 4]);
    assert_eq!(c.border_width, [3 * PX; 4], "medium");
    assert_eq!(style(html, "d").display, Display::Inline);
}

#[test]
fn selectors_combinators_attributes_and_pseudo_classes() {
    let html = r#"<style>
        ul > li { color: #000001 }
        ul li li { color: #000002 }
        h1 + p { color: #000003 }
        h1 ~ div { color: #000004 }
        [data-x] { width: 1px }
        [data-x="a b"] { width: 2px }
        [lang|=en] { height: 3px }
        a[href^="http"][href$=".org"] { height: 4px }
        li:first-child { font-weight: 900 }
        li:last-child { font-weight: 100 }
        div:empty { height: 5px }
        :root { background-color: #000009 }
        * { box-sizing: border-box }
        </style>
        <ul><li id=l1>a<ul><li id=l2>b</li></ul></li><li id=l3>c</li></ul>
        <h1>h</h1><p id=p1>x</p><p id=p2>y</p><div id=d1 data-x="a b"></div>
        <span id=s1 lang="en-GB" data-x>z</span><a id=a1 href="https://example.org">q</a>"#;
    let (doc, s) = styles(html);
    let g = |id: &str| s.get(doc.element_by_id(id).unwrap()).unwrap().clone();
    assert_eq!(g("l1").color, rgb(1));
    assert_eq!(
        g("l2").color,
        rgb(2),
        "descendant li li (0,0,3) beats ul > li (0,0,2)"
    );
    assert_eq!(g("p1").color, rgb(3));
    assert_eq!(g("p2").color, Rgba::BLACK);
    assert_eq!(g("d1").color, rgb(4));
    assert_eq!(g("d1").width, Size::Length(2 * PX));
    assert_eq!(g("d1").height, Size::Length(5 * PX));
    assert_eq!(g("s1").width, Size::Length(PX));
    assert_eq!(g("s1").height, Size::Length(3 * PX));
    assert_eq!(g("a1").height, Size::Length(4 * PX));
    assert_eq!(g("l1").font_weight, 900);
    assert_eq!(g("l3").font_weight, 100);
    assert_eq!(
        g("l2").font_weight,
        100,
        "only child is first and last; last rule wins"
    );
    let html_el = doc.document_element().unwrap();
    assert_eq!(s.get(html_el).unwrap().background_color, rgb(9));
    assert_eq!(g("p1").box_sizing, dexter_engine::BoxSizing::BorderBox);
}

#[test]
fn invalid_and_unsupported_selectors_drop_only_their_rule() {
    let html = "<style>
        p::before { color: red }
        p:hover, p { color: red }
        p { color: #000007 }
        p..x { color: red }
        @media screen { p { color: red } }
        @import url(x.css);
        p { background-color: #000008 }
        </style><p id=p>t</p>";
    let (doc, s) = styles(html);
    let p = s.get(doc.element_by_id("p").unwrap()).unwrap();
    assert_eq!(p.color, rgb(7));
    assert_eq!(p.background_color, rgb(8));
    let c = codes(&s);
    assert_eq!(
        c,
        vec![
            "css-unsupported-selector",
            "css-unsupported-selector",
            "css-invalid-selector",
            "css-at-rule-ignored",
            "css-at-rule-ignored"
        ]
    );
}

#[test]
fn colors_units_and_shorthands() {
    let html = "<style>
        #a { color: #abc; background-color: rgba(10, 20, 30, 0.5); border-top: 2px dashed rgb(1 2 3) }
        #b { color: transparent; background: #00ff0080; margin: 1px 2px; padding: 1em 2em 3em }
        #c { font-size: 2em; width: 50%; margin-left: auto; line-height: 150% }
        #d { font-size: x-large; height: 1in; max-width: none; min-width: 10pt; color: Orange }
        #e { font-size: 10px } #e span { width: 2rem; height: 3ex }
        #f { color: hsl(0, 100%, 50%); width: 10vw; height: calc(1px + 2px) }
        </style>
        <p id=a>t</p><p id=b>t</p><div><p id=c>t</p></div><p id=d>t</p><p id=e><span id=es>t</span></p><p id=f>t</p>";
    let (doc, s) = styles(html);
    let g = |id: &str| s.get(doc.element_by_id(id).unwrap()).unwrap().clone();
    let a = g("a");
    assert_eq!(a.color, rgb(0xaabbcc));
    assert_eq!(
        a.background_color,
        Rgba {
            r: 10,
            g: 20,
            b: 30,
            a: 128
        }
    );
    assert_eq!(a.border_width, [2 * PX, 0, 0, 0]);
    assert_eq!(a.border_style[0], BorderStyle::Dashed);
    assert_eq!(a.border_color[0], rgb(0x010203));
    let b = g("b");
    assert_eq!(b.color, Rgba::TRANSPARENT);
    assert_eq!(
        b.background_color,
        Rgba {
            r: 0,
            g: 255,
            b: 0,
            a: 128
        }
    );
    assert_eq!(
        b.margin,
        [
            Size::Length(PX),
            Size::Length(2 * PX),
            Size::Length(PX),
            Size::Length(2 * PX)
        ]
    );
    assert_eq!(
        b.padding,
        [
            Size::Length(16 * PX),
            Size::Length(32 * PX),
            Size::Length(48 * PX),
            Size::Length(32 * PX)
        ]
    );
    let c = g("c");
    assert_eq!(c.font_size, 32 * PX);
    assert_eq!(c.width, Size::Percent(50_000));
    assert_eq!(c.margin[3], Size::Auto);
    assert_eq!(
        c.line_height,
        LineHeight::Length(48 * PX),
        "percent computes to a length"
    );
    let d = g("d");
    assert_eq!(d.font_size, 24 * PX);
    assert_eq!(d.height, Size::Length(96 * PX));
    assert_eq!(d.max_width, Size::None);
    assert_eq!(
        d.min_width,
        Size::Length(dexter_engine::px_to_lu(10.0 * 4.0 / 3.0))
    );
    assert_eq!(d.color, rgb(0xffa500));
    let es = g("es");
    assert_eq!(es.width, Size::Length(32 * PX), "rem uses the root's 16px");
    assert_eq!(es.height, Size::Length(15 * PX), "ex is half an em of 10px");
    let f = g("f");
    assert_eq!(f.color, Rgba::BLACK);
    assert_eq!(f.width, Size::Auto);
    assert_eq!(f.height, Size::Auto);
    assert_eq!(
        codes(&s)
            .iter()
            .filter(|c| **c == "css-unsupported-value")
            .count(),
        3
    );
}

#[test]
fn negative_and_huge_values() {
    let html = "<style>
        #a { width: -5px; padding: -1px; margin-top: -7px; font-size: -2px; line-height: -1 }
        #b { width: 1e30px; margin-left: -1e30px }
        </style><p id=a>t</p><p id=b>t</p>";
    let (doc, s) = styles(html);
    let a = s.get(doc.element_by_id("a").unwrap()).unwrap();
    assert_eq!(a.width, Size::Auto);
    assert_eq!(a.padding, [Size::Length(0); 4]);
    assert_eq!(
        a.margin[0],
        Size::Length(-7 * PX),
        "negative margins are allowed"
    );
    assert_eq!(a.font_size, 16 * PX);
    assert_eq!(a.line_height, LineHeight::Normal);
    let b = s.get(doc.element_by_id("b").unwrap()).unwrap();
    let max = (dexter_engine::MAX_LENGTH_PX * 64.0) as i32;
    assert_eq!(b.width, Size::Length(max));
    assert_eq!(b.margin[3], Size::Length(-max));
    assert!(codes(&s).contains(&"css-length-clamped"));
}

#[test]
fn overflow_display_and_keywords() {
    let html = "<style>
        #a { overflow: hidden; display: flow-root; white-space: nowrap; text-align: justify }
        #b { overflow: scroll auto; display: grid }
        #c { display: inline-block; white-space: pre-line; text-align: end }
        </style><div id=a></div><div id=b></div><div id=c></div>";
    let (doc, s) = styles(html);
    let g = |id: &str| s.get(doc.element_by_id(id).unwrap()).unwrap().clone();
    assert_eq!(g("a").overflow, Overflow::Hidden);
    assert_eq!(g("a").display, Display::FlowRoot);
    assert_eq!(g("a").white_space, WhiteSpace::NoWrap);
    assert_eq!(g("a").text_align, TextAlign::Justify);
    assert_eq!(
        g("b").overflow,
        Overflow::Visible,
        "two different values unsupported"
    );
    assert_eq!(g("b").display, Display::Grid);
    assert_eq!(g("c").display, Display::InlineBlock);
    assert_eq!(g("c").text_align, TextAlign::Right);
    assert_eq!(g("c").white_space, WhiteSpace::PreLine);
}

#[test]
fn ua_defaults_hide_head_and_scripts() {
    let (doc, s) = styles(
        "<title>t</title><script>x</script><p hidden id=h>a</p><h1 id=h1>b</h1><b id=b>c</b>",
    );
    let g = |n| s.get(n).unwrap().display;
    assert_eq!(g(doc.head().unwrap()), Display::None);
    assert_eq!(g(doc.elements_by_name("script")[0]), Display::None);
    assert_eq!(g(doc.element_by_id("h").unwrap()), Display::None);
    let h1 = s.get(doc.element_by_id("h1").unwrap()).unwrap();
    assert_eq!(h1.font_size, 32 * PX);
    assert_eq!(h1.font_weight, 700);
    assert_eq!(
        s.get(doc.element_by_id("b").unwrap()).unwrap().font_weight,
        700
    );
}

#[test]
fn style_text_is_not_matched_inside_template_and_svg_style_applies() {
    let html = "<template><style>p { color: red }</style></template>
        <svg><style>p { background-color: #0000ff }</style></svg><p id=p>t</p>";
    let s = style(html, "p");
    assert_eq!(s.color, Rgba::BLACK);
    assert_eq!(s.background_color, rgb(0x0000ff));
}

#[test]
fn changing_css_changes_the_computed_value() {
    for c in ["#106a55", "#ff00ff", "#000001"] {
        let html = format!(
            "<style>.band {{ background-color: {c} }} div {{ background-color: #ff0000 }}</style><div class=band id=d></div>"
        );
        let s = style(&html, "d");
        assert_eq!(s.background_color.to_hex(), c);
    }
}

#[test]
fn css_syntax_edge_cases() {
    let html = r#"<style>
        /* comment */ p/**/{color:#000001}
        p { color: #000002; ;; }
        p { color: "unclosed
        p { width: 9px }
        p{height:1px}}} p{min-height: 2px}
        \70 { max-height: 3px }
        p { width: 4px } <!-- --> p { border-left: thick solid }
        "#;
    let s = style(&format!("{html}</style><p id=p>t</p>"), "p");
    assert_eq!(s.color, rgb(2));
    // The bad string's block runs on: `p { width: 9px }` and
    // `p{height:1px}` become nested blocks of that rule, and the stray `}`
    // that follows starts an invalid prelude that eats `p{min-height: 2px}`.
    assert_eq!(s.height, Size::Auto);
    assert_eq!(s.max_height, Size::Length(3 * PX), "escaped type selector");
    assert_eq!(s.width, Size::Length(4 * PX));
    assert_eq!(s.border_width[3], 5 * PX);
    assert_eq!(s.min_height, Size::Auto);
}

#[test]
fn deep_css_nesting_and_limits_are_bounded() {
    let deep = format!(
        "<style>p {{ color: {} }} p {{ width: 3px }}</style><p id=p>t</p>",
        "(".repeat(50_000)
    );
    let (doc, s) = styles(&deep);
    let p = s.get(doc.element_by_id("p").unwrap()).unwrap();
    assert!(codes(&s).contains(&"css-nesting-too-deep"));
    // The unclosed parenthesis swallows the rest of the sheet, as in CSS.
    assert_eq!(p.width, Size::Auto);
    let many: String = (0..2000)
        .map(|i| format!(".c{i} {{ color: red }}"))
        .collect();
    let html = format!("<style>{many}</style><p id=p>t</p>");
    let doc = parse(&html).unwrap();
    let limits = StyleLimits {
        max_selectors: 100,
        max_declarations: 50,
        max_css_bytes: 1 << 20,
        max_diagnostics: 5,
    };
    let s = compute_styles_with(&doc, &limits);
    assert!(s.selector_count <= 100);
    assert!(s.declaration_count <= 50);
    assert!(s.diagnostics().len() <= 5);
    assert!(s.diagnostic_total() >= 1);
    let tiny = StyleLimits {
        max_css_bytes: 10,
        ..StyleLimits::default()
    };
    let s = compute_styles_with(&doc, &tiny);
    assert_eq!(s.selector_count, 0);
    assert_eq!(codes(&s), vec!["css-size-limit"]);
}

#[test]
fn many_elements_style_in_linear_time() {
    let mut html =
        String::from("<style>div p span { color: #000003 } .x .y .z { width: 1px }</style>");
    for _ in 0..20_000 {
        html.push_str("<div><p><span class=z>t</span></p></div>");
    }
    let doc = parse(&html).unwrap();
    let t = std::time::Instant::now();
    let s = compute_styles(&doc);
    assert!(t.elapsed().as_secs() < 10);
    assert!(s.unique_count() < 20);
    // Deep descendant chains on a deep tree stay bounded too.
    let deep = format!(
        "<style>{} b {{ color: red }}</style>{}",
        vec!["a"; 30].join(" "),
        "<a>".repeat(400)
    );
    let doc = parse(&deep).unwrap();
    let t = std::time::Instant::now();
    let _ = compute_styles(&doc);
    assert!(t.elapsed().as_secs() < 10);
}

#[test]
fn styles_reject_ids_from_other_documents() {
    let (_, s) = styles("<p>a</p>");
    let other = parse("<p>b</p>").unwrap();
    assert!(s.get(other.elements_by_name("p")[0]).is_none());
}
