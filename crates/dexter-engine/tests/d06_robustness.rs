//! D04–D06 robustness: random markup and CSS through the whole pipeline.
//!
//! Deterministic pseudo-random documents (fixed seeds) are styled, laid out
//! at several widths, including 0, and painted at random scroll offsets.
//! Every run must finish without panicking, stay within the surface size,
//! and repeat byte for byte. Set `DEXTER_FUZZ_ITERS` for longer runs and
//! `DEXTER_FUZZ_SEED` for other inputs.

use dexter_engine::{Frame, Page, RenderError};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*: a test-data generator, not for security.
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn pick<'a>(&mut self, v: &[&'a str]) -> &'a str {
        v[(self.next() % v.len() as u64) as usize]
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const TAGS: &[&str] = &[
    "div",
    "p",
    "span",
    "b",
    "br",
    "pre",
    "h1",
    "ul",
    "li",
    "table",
    "td",
    "img",
    "svg",
    "a",
    "em",
    "section",
    "blockquote",
    "nobr",
    "template",
    "style",
];
const PROPS: &[&str] = &[
    "display",
    "color",
    "background-color",
    "margin",
    "padding",
    "border",
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "font-size",
    "line-height",
    "white-space",
    "text-align",
    "overflow",
    "box-sizing",
    "font-weight",
    "margin-left",
    "border-top",
    "background",
];
const VALUES: &[&str] = &[
    "0",
    "1px",
    "-3px",
    "10%",
    "auto",
    "none",
    "inherit",
    "initial",
    "unset",
    "block",
    "inline",
    "contents",
    "inline-block",
    "flex",
    "#123",
    "#ff000080",
    "red",
    "rgb(1,2,3)",
    "rgba(0 0 0 / 50%)",
    "2em",
    "1.5",
    "normal",
    "pre",
    "nowrap",
    "pre-wrap",
    "pre-line",
    "center",
    "justify",
    "hidden",
    "scroll",
    "border-box",
    "bold",
    "1e9px",
    "-1e9px",
    "3px solid blue",
    "thick dashed",
    "calc(1px)",
    "!important",
    "\"str",
    "url(x)",
    "{",
    "}",
    ";",
    "(",
    "[",
];
const WORDS: &[&str] = &[
    "a",
    "bb",
    "ccc",
    "  ",
    "\n",
    "\t",
    "&nbsp;",
    "پاکستان",
    "longwordlongwordlongword",
    "x y z",
    "&amp;",
];
const SELECTORS: &[&str] = &[
    "*",
    "p",
    "div",
    ".a",
    "#b",
    "div > p",
    "span + b",
    "p ~ p",
    "[x]",
    "[x=y i]",
    ":root",
    "li:first-child",
    "p::before",
    ":hover",
    "a b c d",
    "..bad",
    "@media screen",
    "td",
    "body",
    "html",
];

fn make_page(r: &mut Rng) -> String {
    let mut s = String::new();
    s.push_str("<style>");
    for _ in 0..r.below(8) {
        s.push_str(r.pick(SELECTORS));
        s.push('{');
        for _ in 0..r.below(5) {
            s.push_str(r.pick(PROPS));
            s.push(':');
            s.push_str(r.pick(VALUES));
            if r.below(3) == 0 {
                s.push(' ');
                s.push_str(r.pick(VALUES));
            }
            s.push(';');
        }
        s.push('}');
    }
    s.push_str("</style>");
    for _ in 0..r.below(40) {
        match r.below(4) {
            0 => {
                let t = r.pick(TAGS);
                s.push('<');
                s.push_str(t);
                if r.below(2) == 0 {
                    s.push_str(" class=a id=b style=\"");
                    s.push_str(r.pick(PROPS));
                    s.push(':');
                    s.push_str(r.pick(VALUES));
                    s.push('"');
                }
                s.push('>');
            }
            1 => {
                s.push_str("</");
                s.push_str(r.pick(TAGS));
                s.push('>');
            }
            _ => s.push_str(r.pick(WORDS)),
        }
    }
    s
}

#[test]
fn random_pages_render_without_panics_and_repeat_exactly() {
    let iters: u64 = std::env::var("DEXTER_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    let seed: u64 = std::env::var("DEXTER_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut r = Rng(seed | 1);
    let mut frame = Frame::new();
    for i in 0..iters {
        let html = make_page(&mut r);
        let mut page = Page::parse(&html).unwrap();
        for _ in 0..3 {
            let w = [0u32, 1, 37, 128, 240, 247, 248, 600][r.below(8) as usize];
            let h = [0u32, 1, 50, 120, 300][r.below(5) as usize];
            let scroll = [-100i64, 0, 7, 1_000_000, i64::MAX, i64::MIN][r.below(6) as usize];
            match page.render(w, h, scroll, &mut frame) {
                Ok(s) => {
                    assert_eq!(
                        frame.pixels().len(),
                        w as usize * h as usize * 4,
                        "case {i}"
                    );
                    assert!(s.paint.surface_bytes <= frame.pixels().len() * 2 + 64);
                    let d = frame.digest();
                    let mut again = Frame::new();
                    let mut fresh = Page::parse(&html).unwrap();
                    fresh.render(w, h, scroll, &mut again).unwrap();
                    assert_eq!(
                        again.digest(),
                        d,
                        "case {i}: fresh page renders the same\n{html}"
                    );
                }
                Err(RenderError::Paint(_)) => assert!(w == 0 || h == 0, "case {i}"),
                Err(e) => panic!("case {i}: {e}"),
            }
        }
    }
}

#[test]
fn r28_one_changed_inherited_style_in_a_repeated_list() {
    let item = "<li><span>item</span></li>";
    let base = format!(
        "<style>ul {{ color: #000000 }} .c {{ color: #ff0000 }}</style><ul>{}</ul>",
        item.repeat(5000)
    );
    let changed = base.replacen("<li>", "<li class=c>", 1);
    let mut a = Page::parse(&changed).unwrap();
    let mut b = Page::parse(&changed).unwrap();
    assert!(
        a.styles().unique_count() < 16,
        "{}",
        a.styles().unique_count()
    );
    let mut fa = Frame::new();
    let mut fb = Frame::new();
    a.render(200, 100, 0, &mut fa).unwrap();
    b.render(200, 100, 0, &mut fb).unwrap();
    assert!(fa == fb);
    let plain = Page::parse(&base).unwrap();
    assert_eq!(
        plain.styles().memory_bytes() / 1024,
        a.styles().memory_bytes() / 1024,
        "one changed item does not grow the style tables"
    );
}
