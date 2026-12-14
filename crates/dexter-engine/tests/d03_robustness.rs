//! D03 robustness: randomized malformed and adversarial input.
//!
//! A small hand-rolled PRNG (SplitMix64, no dependencies) generates markup
//! "token soup" and raw bytes from fixed seeds, so every run checks the same
//! inputs. For each input the test checks: no panic, deterministic output,
//! consistent tree links, limits respected, and that serialization and
//! reparsing also succeed.
//!
//! Set `DEXTER_FUZZ_ITERS` to run more cases (default 1500 per generator).

use dexter_engine::{Document, NodeId, ParseLimits, ParseOptions, parse_bytes, parse_with};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

const TAGS: &[&str] = &[
    "html",
    "head",
    "body",
    "div",
    "p",
    "span",
    "b",
    "i",
    "a",
    "em",
    "strong",
    "nobr",
    "font",
    "u",
    "s",
    "code",
    "li",
    "ul",
    "ol",
    "dd",
    "dt",
    "dl",
    "h1",
    "h3",
    "table",
    "tbody",
    "thead",
    "tr",
    "td",
    "th",
    "caption",
    "col",
    "colgroup",
    "select",
    "option",
    "optgroup",
    "textarea",
    "title",
    "style",
    "script",
    "template",
    "noscript",
    "frameset",
    "frame",
    "br",
    "img",
    "hr",
    "input",
    "button",
    "form",
    "pre",
    "listing",
    "svg",
    "math",
    "mi",
    "foreignObject",
    "path",
    "desc",
    "annotation-xml",
    "xmp",
    "iframe",
    "noembed",
    "applet",
    "marquee",
    "object",
    "ruby",
    "rt",
    "rp",
    "image",
    "meta",
    "link",
    "base",
    "x-y",
    "plaintext",
];

const PIECES: &[&str] = &[
    "text",
    " ",
    "\n",
    "\t",
    "  ",
    "&amp;",
    "&lt",
    "&copy",
    "&notit;",
    "&#x41;",
    "&#0;",
    "&#xD800;",
    "&#128;",
    "&bogus;",
    "&",
    "<",
    ">",
    "</",
    "<!--",
    "-->",
    "--!>",
    "<!-->",
    "<!doctype html>",
    "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">",
    "<![CDATA[",
    "]]>",
    "<?php ?>",
    "\0",
    "\r\n",
    "\r",
    "پاکستان",
    "😀",
    "\u{202E}",
    "'",
    "\"",
    "=",
    "/",
    "/>",
    "<a href=\"x\">",
    "<p/>",
    "</p>",
    "</br>",
    "</table>",
    "</body>",
    "</html>",
    "<!-- <!-- -->",
    "<script><!--<script>",
    "</script>",
    "<font color=red>",
    "<input type=hidden>",
    "<td>",
    "<tr>",
];

fn soup(rng: &mut Rng, max_len: usize) -> String {
    let mut s = String::new();
    while s.len() < max_len {
        match rng.below(10) {
            0..=2 => {
                s.push('<');
                if rng.below(4) == 0 {
                    s.push('/');
                }
                let tag = rng.pick(TAGS);
                if rng.below(5) == 0 {
                    s.push_str(&tag.to_ascii_uppercase());
                } else {
                    s.push_str(tag);
                }
                for _ in 0..rng.below(4) {
                    s.push(' ');
                    s.push_str(rng.pick(&[
                        "id", "class", "style", "type", "color", "href", "a", "A", "encoding",
                    ]));
                    match rng.below(5) {
                        0 => {}
                        1 => s.push_str("=x"),
                        2 => s.push_str("=\"v &amp; w\""),
                        3 => s.push_str("='text/html'"),
                        _ => s.push_str("=hidden"),
                    }
                }
                match rng.below(8) {
                    0 => s.push_str("/>"),
                    1 => {} // unterminated tag
                    _ => s.push('>'),
                }
            }
            3..=7 => s.push_str(rng.pick(PIECES)),
            _ => {
                let c = char::from_u32(rng.below(0x3000) as u32).unwrap_or('?');
                s.push(c);
            }
        }
    }
    s
}

fn random_limits(rng: &mut Rng) -> ParseLimits {
    let mut l = ParseLimits::DEFAULT;
    if rng.below(3) == 0 {
        l.max_depth = rng.below(12);
    }
    if rng.below(3) == 0 {
        l.max_nodes = rng.below(60);
    }
    if rng.below(4) == 0 {
        l.max_attributes = rng.below(3);
    }
    if rng.below(4) == 0 {
        l.max_diagnostics = rng.below(5);
    }
    l
}

fn iterations() -> usize {
    std::env::var("DEXTER_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500)
}

fn check_links(doc: &Document) {
    let root = doc.root();
    assert!(doc.node(root).parent().is_none());
    let mut seen = 0usize;
    for n in doc.descendants(root) {
        seen += 1;
        let kids: Vec<NodeId> = n.children().map(|c| c.id()).collect();
        assert_eq!(n.first_child().map(|c| c.id()), kids.first().copied());
        assert_eq!(n.last_child().map(|c| c.id()), kids.last().copied());
        for (i, k) in kids.iter().enumerate() {
            let kr = doc.node(*k);
            assert_eq!(kr.parent().map(|p| p.id()), Some(n.id()));
            assert_eq!(
                kr.prev_sibling().map(|p| p.id()),
                i.checked_sub(1).map(|j| kids[j])
            );
            assert_eq!(kr.next_sibling().map(|p| p.id()), kids.get(i + 1).copied());
        }
    }
    assert!(seen <= doc.node_count());
    assert!(doc.document_element().is_some());
    assert!(doc.head().is_some());
    assert!(doc.body().is_some());
    for d in doc.diagnostics() {
        assert!(d.line >= 1 && d.column >= 1);
    }
}

fn check(input: &str, limits: ParseLimits) {
    let opts = ParseOptions { limits };
    let a = parse_with(input, &opts).expect("within input limit");
    let b = parse_with(input, &opts).expect("within input limit");
    assert_eq!(
        a.debug_dump(),
        b.debug_dump(),
        "deterministic tree for {input:?}"
    );
    assert_eq!(
        a.diagnostics(),
        b.diagnostics(),
        "deterministic diagnostics"
    );
    check_links(&a);
    // The implied html/head/body and the doctype are exempt (HQ-A001-06).
    let cap_nodes = limits.max_nodes.max(1) + 4;
    assert!(
        a.node_count() <= cap_nodes,
        "nodes {} > {cap_nodes}",
        a.node_count()
    );
    assert!(
        a.max_open_depth() <= limits.max_depth.max(2),
        "open depth for {input:?}"
    );
    assert!(
        a.tree_depth() <= limits.max_depth.max(2),
        "tree depth for {input:?}"
    );
    assert!(a.diagnostics().len() <= limits.max_diagnostics);
    let html = a.to_html();
    let re = parse_with(&html, &ParseOptions::default()).expect("reparse");
    check_links(&re);
    let _ = a.visible_text(a.root());
}

#[test]
fn random_markup_soup_never_panics_and_is_deterministic() {
    let mut rng = Rng(0xD3C7_E201);
    for _ in 0..iterations() {
        let len = 1 + rng.below(600);
        let input = soup(&mut rng, len);
        check(&input, ParseLimits::DEFAULT);
    }
}

#[test]
fn random_markup_with_tiny_limits_respects_them() {
    let mut rng = Rng(0x11A1_7500);
    for _ in 0..iterations() {
        let len = 1 + rng.below(400);
        let input = soup(&mut rng, len);
        let limits = random_limits(&mut rng);
        check(&input, limits);
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng(0xB17E_5000);
    for _ in 0..iterations() {
        let len = rng.below(300);
        let bytes: Vec<u8> = (0..len)
            .map(|_| match rng.below(4) {
                0 => b"<>/=&;!-\"' \n"[rng.below(12)],
                1 => b'a' + rng.below(26) as u8,
                _ => rng.below(256) as u8,
            })
            .collect();
        let a = parse_bytes(&bytes, &ParseOptions::default()).expect("accepted");
        let b = parse_bytes(&bytes, &ParseOptions::default()).expect("accepted");
        assert_eq!(a.debug_dump(), b.debug_dump());
        check_links(&a);
    }
}

#[test]
fn adversarial_shapes_finish_quickly() {
    let cases: Vec<String> = vec![
        "<b>".repeat(20_000) + &"<p>x".repeat(2_000),
        "<a>".repeat(20_000),
        "<table>".repeat(5_000),
        "<td>".repeat(20_000),
        "<svg>".repeat(10_000),
        "<select><option>".repeat(5_000),
        "<!--".repeat(20_000),
        "&".repeat(100_000),
        "&#99999999999999999999999999;".repeat(1_000),
        "<p ".to_string() + &"a ".repeat(50_000),
        "<div>".repeat(1_000) + &"<b><i><u>x</p>".repeat(3_000),
        "<i>".repeat(3) + &"<div><b><i><s><u>t</div>".repeat(3_000),
        "</div>".repeat(50_000),
        "<li>".repeat(20_000),
        "<dd><dt>".repeat(10_000),
    ];
    for (i, c) in cases.iter().enumerate() {
        let start = std::time::Instant::now();
        let doc = parse_with(c, &ParseOptions::default()).expect("accepted");
        check_links(&doc);
        assert!(doc.max_open_depth() <= ParseLimits::DEFAULT.max_depth);
        let elapsed = start.elapsed();
        // generous bound for unoptimized test builds on slow machines
        assert!(elapsed.as_secs() < 20, "case {i} took {elapsed:?}");
    }
}
