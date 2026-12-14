//! Style computation (D04): collects the user-agent sheet, embedded
//! `<style>` sheets and `style` attributes, matches selectors, runs the
//! cascade and computes the values that layout and paint read.
//!
//! The cascade orders declarations by origin and importance (user-agent
//! normal, author normal, author `!important`), then specificity (a `style`
//! attribute beats every selector), then source order. Inherited properties
//! (`color`, `font-*`, `line-height`, `text-align`, `white-space`) take the
//! parent's computed value when nothing applies; the others take their
//! initial value. `inherit`, `initial` and `unset` work for every property.
//!
//! Identical computed styles are stored once and shared between elements
//! (each element keeps a 32-bit index), so a page with many similar
//! elements does not hold a copy per element.

use std::collections::HashMap;

use crate::css::{self, DeclError, RawRule, Source};
use crate::diagnostics::{Diagnostic, Severity};
use crate::dom::{Document, Namespace, NodeData, NodeId, NodeRef};
use crate::properties::{
    self, FontSizeSpec, FontWeightSpec, LineHeightSpec, PROP_COUNT, PropError, PropId, SpecColor,
    SpecLen, Value, Wide,
};
use crate::selector::{self, Selector, SelectorError, Simple};

/// Layout units: 1/64 of a CSS pixel. All computed lengths and layout
/// geometry use this fixed-point type, so results are exact and identical on
/// every platform.
pub type Lu = i32;

/// Layout units per CSS pixel.
pub const LU_PER_PX: i32 = 64;

/// Largest absolute length a computed value may hold, in CSS px (2^23).
/// Larger specified lengths are clamped with a `css-length-clamped`
/// diagnostic. Sums of several clamped lengths still fit in [`Lu`].
pub const MAX_LENGTH_PX: f64 = 8_388_608.0;

/// Converts CSS px to layout units, rounding to nearest and clamping to
/// ±[`MAX_LENGTH_PX`].
pub fn px_to_lu(px: f64) -> Lu {
    let v = (px * f64::from(LU_PER_PX)).round();
    let max = MAX_LENGTH_PX * f64::from(LU_PER_PX);
    if v.is_nan() {
        0
    } else {
        v.clamp(-max, max) as Lu
    }
}

/// An sRGB colour with straight (non-premultiplied) alpha.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 255 is opaque.
    pub a: u8,
}

impl Rgba {
    /// Fully transparent black.
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };
    /// Opaque black.
    pub const BLACK: Rgba = Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 255,
    };
    /// Opaque white.
    pub const WHITE: Rgba = Rgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };

    /// `#rrggbb` or `#rrggbbaa` when not opaque.
    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
}

/// Computed `display`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum Display {
    Block,
    Inline,
    ListItem,
    None,
    InlineBlock,
    FlowRoot,
    Contents,
    Flex,
    InlineFlex,
    Grid,
    InlineGrid,
    Table,
    InlineTable,
    TableRowGroup,
    TableHeaderGroup,
    TableFooterGroup,
    TableRow,
    TableCell,
    TableColumnGroup,
    TableColumn,
    TableCaption,
}

/// Computed `text-align` (left-to-right only: `start` is `Left`).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum TextAlign {
    Left,
    Right,
    Center,
    Justify,
}

/// Computed `white-space`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum WhiteSpace {
    Normal,
    NoWrap,
    Pre,
    PreWrap,
    PreLine,
}

impl WhiteSpace {
    /// Are runs of spaces and tabs collapsed?
    pub fn collapses_spaces(self) -> bool {
        matches!(
            self,
            WhiteSpace::Normal | WhiteSpace::NoWrap | WhiteSpace::PreLine
        )
    }
    /// Are newlines kept as forced breaks?
    pub fn keeps_newlines(self) -> bool {
        matches!(
            self,
            WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine
        )
    }
    /// May lines wrap at spaces?
    pub fn wraps(self) -> bool {
        matches!(
            self,
            WhiteSpace::Normal | WhiteSpace::PreWrap | WhiteSpace::PreLine
        )
    }
}

/// Computed `overflow` (one value for both axes).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum Overflow {
    Visible,
    Hidden,
    Clip,
    Scroll,
    Auto,
}

impl Overflow {
    /// Everything except `visible` clips descendants to the padding box.
    /// Dexter 0.1 draws no scrollbars: `scroll` and `auto` clip like `hidden`.
    pub fn clips(self) -> bool {
        self != Overflow::Visible
    }
}

/// Computed `border-*-style`. Dexter paints every visible style as solid.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum BorderStyle {
    None,
    Hidden,
    Solid,
    Dashed,
    Dotted,
    Double,
    Groove,
    Ridge,
    Inset,
    Outset,
}

/// Computed `box-sizing`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum BoxSizing {
    ContentBox,
    BorderBox,
}

/// A length, a percentage of the containing block, or `auto`.
/// Percentages are stored in thousandths of a percent (`50%` is 50000).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub enum Size {
    Auto,
    Length(Lu),
    Percent(i32),
    /// `none` (only for max-width and max-height).
    None,
}

impl Size {
    /// Resolves against a containing block size. `None` when auto, `none`
    /// or a percentage of an indefinite size.
    pub fn resolve(self, base: Option<Lu>) -> Option<Lu> {
        match self {
            Size::Length(l) => Some(l),
            Size::Percent(p) => base.map(|b| percent_of(b, p)),
            Size::Auto | Size::None => None,
        }
    }
}

/// `base * p / 100000` with rounding toward zero, saturating.
pub fn percent_of(base: Lu, p: i32) -> Lu {
    let v = i64::from(base) * i64::from(p) / 100_000;
    v.clamp(i64::from(Lu::MIN), i64::from(Lu::MAX)) as Lu
}

/// Computed `line-height`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum LineHeight {
    /// Font metrics decide (see [`crate::FontMetrics::normal_line_height`]).
    Normal,
    /// A multiple of the element's font size, in 1/1024 units (inherited as
    /// a number).
    Number(i32),
    /// An absolute length.
    Length(Lu),
}

/// The computed values Dexter uses for layout and paint.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
#[allow(missing_docs)]
pub struct ComputedStyle {
    pub display: Display,
    pub color: Rgba,
    pub background_color: Rgba,
    /// Font size in layout units.
    pub font_size: Lu,
    pub family: crate::Family,
    pub font_weight: u16,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub white_space: WhiteSpace,
    pub overflow: Overflow,
    /// Top, right, bottom, left.
    pub margin: [Size; 4],
    /// Top, right, bottom, left (never auto).
    pub padding: [Size; 4],
    /// Used border widths (0 when the style is none or hidden).
    pub border_width: [Lu; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Rgba; 4],
    pub width: Size,
    pub height: Size,
    pub min_width: Size,
    pub min_height: Size,
    pub max_width: Size,
    pub max_height: Size,
    pub box_sizing: BoxSizing,
}

impl ComputedStyle {
    /// Initial values (CSS defaults), with Dexter's default font size of
    /// 16px and black text.
    pub fn initial() -> ComputedStyle {
        ComputedStyle {
            display: Display::Inline,
            color: Rgba::BLACK,
            background_color: Rgba::TRANSPARENT,
            font_size: 16 * LU_PER_PX,
            family: crate::Family::Serif,
            font_weight: 400,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Left,
            white_space: WhiteSpace::Normal,
            overflow: Overflow::Visible,
            margin: [Size::Length(0); 4],
            padding: [Size::Length(0); 4],
            border_width: [0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [Rgba::BLACK; 4],
            width: Size::Auto,
            height: Size::Auto,
            min_width: Size::Auto,
            min_height: Size::Auto,
            max_width: Size::None,
            max_height: Size::None,
            box_sizing: BoxSizing::ContentBox,
        }
    }

    /// Bold text (weight 600 or more)?
    pub fn is_bold(&self) -> bool {
        self.font_weight >= 600
    }
}

/// Limits for the style stage. Exceeding one drops the excess with a
/// `limit` diagnostic; it never aborts styling.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StyleLimits {
    /// Total bytes of stylesheet text and `style` attributes read.
    pub max_css_bytes: usize,
    /// Selectors kept across all author sheets.
    pub max_selectors: usize,
    /// Declarations kept across all author sheets and attributes.
    pub max_declarations: usize,
    /// Diagnostics stored (more are counted).
    pub max_diagnostics: usize,
}

impl Default for StyleLimits {
    fn default() -> Self {
        StyleLimits {
            max_css_bytes: 4 * 1024 * 1024,
            max_selectors: 65_536,
            max_declarations: 262_144,
            max_diagnostics: 1000,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Level {
    UaNormal = 0,
    AuthorNormal = 1,
    AuthorImportant = 2,
}

struct Decl {
    prop: PropId,
    value: Value,
    important: bool,
}

struct RuleEntry {
    selector: Selector,
    decls: std::ops::Range<u32>,
    /// Source order across all sheets (user agent first).
    order: u32,
    ua: bool,
}

/// Compiled rules with buckets keyed by the subject compound.
struct RuleSet {
    rules: Vec<RuleEntry>,
    decls: Vec<Decl>,
    by_id: HashMap<String, Vec<u32>>,
    by_class: HashMap<String, Vec<u32>>,
    by_type: HashMap<String, Vec<u32>>,
    universal: Vec<u32>,
}

impl RuleSet {
    fn new() -> RuleSet {
        RuleSet {
            rules: Vec::new(),
            decls: Vec::new(),
            by_id: HashMap::new(),
            by_class: HashMap::new(),
            by_type: HashMap::new(),
            universal: Vec::new(),
        }
    }

    fn add(&mut self, selector: Selector, decls: std::ops::Range<u32>, ua: bool) {
        let idx = u32::try_from(self.rules.len()).unwrap_or(u32::MAX);
        let subject = &selector.compounds[0].simples;
        let key = subject
            .iter()
            .find_map(|s| match s {
                Simple::Id(i) => Some((0, i.clone())),
                _ => None,
            })
            .or_else(|| {
                subject.iter().find_map(|s| match s {
                    Simple::Class(c) => Some((1, c.clone())),
                    _ => None,
                })
            })
            .or_else(|| {
                subject.iter().find_map(|s| match s {
                    Simple::Type(t) => Some((2, t.to_ascii_lowercase())),
                    _ => None,
                })
            });
        match key {
            Some((0, k)) => self.by_id.entry(k).or_default().push(idx),
            Some((1, k)) => self.by_class.entry(k).or_default().push(idx),
            Some((_, k)) => self.by_type.entry(k).or_default().push(idx),
            None => self.universal.push(idx),
        }
        self.rules.push(RuleEntry {
            selector,
            decls,
            order: idx,
            ua,
        });
    }
}

/// The user-agent stylesheet: the subset of the HTML rendering section
/// that Dexter's properties can express.
pub const UA_STYLESHEET: &str = r#"
html, address, blockquote, body, center, dialog, div, figure, figcaption,
footer, form, header, hr, legend, listing, main, p, plaintext, pre, search,
xmp, article, aside, h1, h2, h3, h4, h5, h6, hgroup, nav, section, dl, dt,
dd, ol, ul, menu, dir, fieldset, details, summary, optgroup, table, caption,
colgroup, col, thead, tbody, tfoot, tr, td, th { display: block }
li { display: list-item }
area, base, basefont, datalist, head, link, meta, noembed, noframes, param,
rp, script, style, template, title, [hidden] { display: none }
table { display: table } caption { display: table-caption }
colgroup { display: table-column-group } col { display: table-column }
thead { display: table-header-group } tbody { display: table-row-group }
tfoot { display: table-footer-group } tr { display: table-row }
td, th { display: table-cell }
body { margin: 8px }
pre, code, kbd, samp { font-family: monospace }
a[href] { color: #1457b7 }
p, blockquote, figure, listing, plaintext, pre, xmp, dl, menu, ol, ul, dir { margin-top: 1em; margin-bottom: 1em }
blockquote, figure { margin-left: 40px; margin-right: 40px }
dd { margin-left: 40px }
ol, ul, menu, dir { padding-left: 40px }
ol ol, ol ul, ul ol, ul ul, ol menu, ul menu, menu ol, menu ul, menu menu { margin-top: 0; margin-bottom: 0 }
h1 { font-size: 2em; margin-top: 0.67em; margin-bottom: 0.67em }
h2 { font-size: 1.5em; margin-top: 0.83em; margin-bottom: 0.83em }
h3 { font-size: 1.17em; margin-top: 1em; margin-bottom: 1em }
h4 { margin-top: 1.33em; margin-bottom: 1.33em }
h5 { font-size: 0.83em; margin-top: 1.67em; margin-bottom: 1.67em }
h6 { font-size: 0.67em; margin-top: 2.33em; margin-bottom: 2.33em }
h1, h2, h3, h4, h5, h6, b, strong, th { font-weight: bold }
button { display:block; background-color:#e7ebef; color:#152232; padding:6px 12px; margin:6px 0; border:1px solid #687786; text-align:center }
small { font-size: smaller } big { font-size: larger }
pre, xmp, listing, plaintext, textarea { white-space: pre }
nobr { white-space: nowrap }
center, th { text-align: center }
hr { color: gray; border-style: inset; border-width: 1px; margin: 0.5em auto }
fieldset { margin-left: 2px; margin-right: 2px; border: 2px groove; padding: 0.35em 0.75em 0.625em }
"#;

/// Elements Dexter 0.1 cannot render (replaced content and form controls).
/// Layout skips them with a `replaced-element-unsupported` diagnostic.
pub(crate) fn is_unrendered_replaced(name: &str) -> bool {
    matches!(
        name,
        "img"
            | "input"
            | "select"
            | "textarea"
            | "video"
            | "audio"
            | "canvas"
            | "iframe"
            | "object"
            | "embed"
            | "picture"
            | "meter"
            | "progress"
    )
}

/// Computed styles for one document.
pub struct Styles {
    unique: Vec<ComputedStyle>,
    /// Style index per node slot; `u32::MAX` for nodes without a style
    /// (the document, doctypes, comments). Text nodes use their parent's.
    by_node: Vec<u32>,
    doc_id: crate::dom::DocumentId,
    diagnostics: Vec<Diagnostic>,
    diagnostic_total: usize,
    /// Author selectors kept.
    pub selector_count: usize,
    /// Author declarations kept.
    pub declaration_count: usize,
}

impl std::fmt::Debug for Styles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Styles")
            .field("unique", &self.unique.len())
            .field("nodes", &self.by_node.len())
            .finish()
    }
}

impl Styles {
    /// Computed style of an element or text node (text nodes share their
    /// parent's). `None` for other nodes and for ids of another document.
    pub fn get(&self, id: NodeId) -> Option<&ComputedStyle> {
        self.index(id).map(|i| &self.unique[i as usize])
    }

    /// Index of the node's shared style, for [`Styles::by_index`].
    pub fn index(&self, id: NodeId) -> Option<u32> {
        if id.document() != self.doc_id {
            return None;
        }
        let i = *self.by_node.get(id.index() as usize)?;
        (i != u32::MAX).then_some(i)
    }

    /// A shared style by index.
    pub fn by_index(&self, i: u32) -> &ComputedStyle {
        &self.unique[i as usize]
    }

    /// Number of distinct computed styles.
    pub fn unique_count(&self) -> usize {
        self.unique.len()
    }

    /// Bytes held by the style tables (capacity based).
    pub fn memory_bytes(&self) -> usize {
        self.unique.capacity() * std::mem::size_of::<ComputedStyle>()
            + self.by_node.capacity() * std::mem::size_of::<u32>()
    }

    /// Style diagnostics (CSS syntax, unsupported features, limits). Line
    /// and column count within the stylesheet or attribute named in the
    /// detail.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Diagnostics produced, including those not stored.
    pub fn diagnostic_total(&self) -> usize {
        self.diagnostic_total
    }
}

struct Ctx {
    diags: Vec<Diagnostic>,
    total: usize,
    cap: usize,
    bytes_left: usize,
    limits: StyleLimits,
    /// Declarations owned by the user-agent sheet.
    ua_decls: usize,
    /// Author selectors kept so far.
    author_selectors: usize,
}

// The headless renderer targets a screen. Do not treat commas inside
// unsupported function arguments as top-level alternatives.
fn screen_media(media: &str) -> (bool, bool) {
    if media.trim_ascii().is_empty() {
        return (true, false);
    }
    if media.contains(['"', '\'', '\\', '/', '[', '{']) {
        return (false, true);
    }
    let mut depth = 0usize;
    let mut matched = false;
    let mut unsupported = false;
    let mut start = 0;
    for (end, byte) in media.bytes().chain(std::iter::once(b',')).enumerate() {
        match byte {
            b'(' => depth += 1,
            b')' if depth == 0 => return (matched, true),
            b')' => depth -= 1,
            b',' if depth == 0 => {
                let mut parts = media[start..end].split_ascii_whitespace();
                start = end + 1;
                let first = parts.next().unwrap_or("");
                let negate = first.eq_ignore_ascii_case("not");
                let kind = if negate || first.eq_ignore_ascii_case("only") {
                    parts.next().unwrap_or("")
                } else {
                    first
                };
                let screen =
                    kind.eq_ignore_ascii_case("screen") || kind.eq_ignore_ascii_case("all");
                if parts.next().is_some()
                    || !(screen
                        || kind.eq_ignore_ascii_case("print")
                        || kind.eq_ignore_ascii_case("speech"))
                {
                    unsupported = true;
                } else {
                    matched |= screen != negate;
                }
            }
            _ => {}
        }
    }
    (matched, unsupported || depth != 0)
}

impl Ctx {
    fn diag(
        &mut self,
        severity: Severity,
        code: &'static str,
        src: Option<(&Source, u32)>,
        detail: String,
    ) {
        self.total += 1;
        if self.diags.len() >= self.cap {
            return;
        }
        let (offset, line, column) = match src {
            Some((s, pos)) => {
                let (l, c) = s.line_col(pos);
                (pos as usize, l, c)
            }
            None => (0, 0, 0),
        };
        self.diags.push(Diagnostic {
            severity,
            code,
            offset,
            line,
            column,
            detail,
        });
    }
}

fn add_decls(
    raw: &[css::RawDecl],
    out: &mut Vec<Decl>,
    ctx: &mut Ctx,
    src: Option<&Source>,
    origin: &str,
    max: usize,
) {
    for d in raw {
        match properties::parse(&d.name, &d.value) {
            Ok(list) => {
                for (prop, value) in list {
                    if out.len() >= max {
                        ctx.diag(
                            Severity::Limit,
                            "css-declaration-limit",
                            src.map(|s| (s, d.pos)),
                            origin.to_string(),
                        );
                        return;
                    }
                    out.push(Decl {
                        prop,
                        value,
                        important: d.important,
                    });
                }
            }
            Err(e) => {
                let (sev, code, why) = match e {
                    PropError::Unknown => (
                        Severity::Unsupported,
                        "css-unsupported-property",
                        String::new(),
                    ),
                    PropError::Invalid => {
                        (Severity::ParseError, "css-invalid-value", String::new())
                    }
                    PropError::Unsupported(w) => (
                        Severity::Unsupported,
                        "css-unsupported-value",
                        format!(", {w}"),
                    ),
                };
                ctx.diag(
                    sev,
                    code,
                    src.map(|s| (s, d.pos)),
                    format!("{origin}: {}: {}{why}", d.name, css::to_text(&d.value)),
                );
            }
        }
    }
}

fn decl_errors(errs: &[(DeclError, u32)], ctx: &mut Ctx, src: &Source, origin: &str) {
    for (e, pos) in errs {
        let code = match e {
            DeclError::Malformed => "css-malformed-declaration",
            DeclError::NestedRule => "css-nested-rule-unsupported",
        };
        ctx.diag(
            Severity::ParseError,
            code,
            Some((src, *pos)),
            origin.to_string(),
        );
    }
}

/// Parses one stylesheet into the rule set.
fn add_sheet(set: &mut RuleSet, text: &str, ua: bool, origin: &str, ctx: &mut Ctx) {
    let src = Source::new(text);
    let mut deep = false;
    let values = css::component_values(&src, &mut deep);
    if deep {
        ctx.diag(
            Severity::Limit,
            "css-nesting-too-deep",
            None,
            format!(
                "{origin}: blocks nested more than {} levels were skipped",
                css::MAX_BLOCK_DEPTH
            ),
        );
    }
    for rule in css::rules(values) {
        match rule {
            RawRule::At { name, pos } => {
                ctx.diag(
                    Severity::Unsupported,
                    "css-at-rule-ignored",
                    Some((&src, pos)),
                    format!("{origin}: @{name}"),
                );
            }
            RawRule::Incomplete { pos } => {
                ctx.diag(
                    Severity::ParseError,
                    "css-incomplete-rule",
                    Some((&src, pos)),
                    origin.to_string(),
                );
            }
            RawRule::Qualified {
                prelude,
                block,
                pos,
            } => {
                let sels = match selector::parse_list(&prelude) {
                    Ok(s) => s,
                    Err(e) => {
                        let (sev, code) = match e {
                            SelectorError::Invalid => {
                                (Severity::ParseError, "css-invalid-selector")
                            }
                            SelectorError::Unsupported(_) => {
                                (Severity::Unsupported, "css-unsupported-selector")
                            }
                            SelectorError::TooComplex => {
                                (Severity::Limit, "css-selector-too-complex")
                            }
                        };
                        let what = match &e {
                            SelectorError::Unsupported(n) => format!(" ({n})"),
                            _ => String::new(),
                        };
                        ctx.diag(
                            sev,
                            code,
                            Some((&src, pos)),
                            format!("{origin}: {}{what}", css::to_text(&prelude).trim()),
                        );
                        continue;
                    }
                };
                let mut errs = Vec::new();
                let raw = css::declarations(&block, &mut errs);
                decl_errors(&errs, ctx, &src, origin);
                let start = u32::try_from(set.decls.len()).unwrap_or(u32::MAX);
                let max = if ua {
                    usize::MAX
                } else {
                    ctx.ua_decls.saturating_add(ctx.limits.max_declarations)
                };
                add_decls(&raw, &mut set.decls, ctx, Some(&src), origin, max);
                let end = u32::try_from(set.decls.len()).unwrap_or(u32::MAX);
                for s in sels {
                    if !ua {
                        if ctx.author_selectors >= ctx.limits.max_selectors {
                            ctx.diag(
                                Severity::Limit,
                                "css-selector-limit",
                                Some((&src, pos)),
                                origin.to_string(),
                            );
                            return;
                        }
                        ctx.author_selectors += 1;
                    }
                    set.add(s, start..end, ua);
                }
            }
        }
    }
}

/// Is the node inside a `template` (inert content)?
fn in_template(n: NodeRef<'_>) -> bool {
    let mut p = n.parent();
    while let Some(x) = p {
        if x.is_html_element("template") {
            return true;
        }
        p = x.parent();
    }
    false
}

fn resolve_len(l: SpecLen, font_size: Lu, root_font: Lu) -> Size {
    match l {
        SpecLen::Px(v) => Size::Length(px_to_lu(v)),
        SpecLen::Em(v) => Size::Length(px_to_lu(v * f64::from(font_size) / f64::from(LU_PER_PX))),
        SpecLen::Rem(v) => Size::Length(px_to_lu(v * f64::from(root_font) / f64::from(LU_PER_PX))),
        SpecLen::Percent(v) => {
            let p = (v * 1000.0).round().clamp(-1e9, 1e9) as i32;
            Size::Percent(p)
        }
        SpecLen::Auto => Size::Auto,
        SpecLen::None => Size::None,
    }
}

fn is_inherited(p: PropId) -> bool {
    matches!(
        p,
        PropId::Color
            | PropId::FontSize
            | PropId::FontWeight
            | PropId::LineHeight
            | PropId::TextAlign
            | PropId::WhiteSpace
            | PropId::FontFamily
    )
}

/// Computes an element's style from its cascaded values.
fn compute(
    cascaded: &[Option<&Value>; PROP_COUNT],
    parent: &ComputedStyle,
    root_font: Lu,
    clamped: &mut bool,
) -> ComputedStyle {
    let init = ComputedStyle::initial();
    let mut s = init.clone();
    // Start from inheritance for inherited properties.
    s.color = parent.color;
    s.font_size = parent.font_size;
    s.family = parent.family;
    s.font_weight = parent.font_weight;
    s.line_height = parent.line_height;
    s.text_align = parent.text_align;
    s.white_space = parent.white_space;

    // Resolve a wide keyword: Some(true) = take parent, Some(false) = take
    // initial, None = a real value.
    let wide = |p: PropId| -> Option<bool> {
        match cascaded[p as usize] {
            Some(Value::Wide(Wide::Inherit)) => Some(true),
            Some(Value::Wide(Wide::Initial)) => Some(false),
            Some(Value::Wide(Wide::Unset)) => Some(is_inherited(p)),
            _ => None,
        }
    };
    let get = |p: PropId| cascaded[p as usize];

    // font-size first: other lengths depend on it.
    match wide(PropId::FontSize) {
        Some(true) => s.font_size = parent.font_size,
        Some(false) => s.font_size = init.font_size,
        None => {
            if let Some(Value::FontSize(f)) = get(PropId::FontSize) {
                let pf = f64::from(parent.font_size) / f64::from(LU_PER_PX);
                let px = match *f {
                    FontSizeSpec::Absolute(v) => v,
                    FontSizeSpec::Smaller => pf / 1.2,
                    FontSizeSpec::Larger => pf * 1.2,
                    FontSizeSpec::Len(SpecLen::Px(v)) => v,
                    FontSizeSpec::Len(SpecLen::Em(v)) => v * pf,
                    FontSizeSpec::Len(SpecLen::Rem(v)) => {
                        v * f64::from(root_font) / f64::from(LU_PER_PX)
                    }
                    FontSizeSpec::Len(SpecLen::Percent(v)) => v * pf / 100.0,
                    FontSizeSpec::Len(_) => pf,
                };
                if px > MAX_LENGTH_PX {
                    *clamped = true;
                }
                s.font_size = px_to_lu(px).max(0);
            }
        }
    }
    let fs = s.font_size;

    macro_rules! simple {
        ($prop:expr, $field:ident, $variant:ident) => {
            match wide($prop) {
                Some(true) => s.$field = parent.$field,
                Some(false) => s.$field = init.$field,
                None => {
                    if let Some(Value::$variant(v)) = get($prop) {
                        s.$field = *v;
                    }
                }
            }
        };
    }
    simple!(PropId::Display, display, Display);
    simple!(PropId::TextAlign, text_align, TextAlign);
    simple!(PropId::WhiteSpace, white_space, WhiteSpace);
    simple!(PropId::Overflow, overflow, Overflow);
    simple!(PropId::BoxSizing, box_sizing, BoxSizing);

    simple!(PropId::FontFamily, family, FontFamily);
    match wide(PropId::FontWeight) {
        Some(true) => s.font_weight = parent.font_weight,
        Some(false) => s.font_weight = init.font_weight,
        None => {
            if let Some(Value::FontWeight(w)) = get(PropId::FontWeight) {
                let pw = parent.font_weight;
                s.font_weight = match *w {
                    FontWeightSpec::Absolute(v) => v,
                    // CSS Fonts 4 relative weight table.
                    FontWeightSpec::Bolder => match pw {
                        0..350 => 400,
                        350..550 => 700,
                        550..900 => 900,
                        _ => pw,
                    },
                    FontWeightSpec::Lighter => match pw {
                        0..100 => pw,
                        100..550 => 100,
                        550..750 => 400,
                        _ => 700,
                    },
                };
            }
        }
    }

    match wide(PropId::LineHeight) {
        Some(true) => s.line_height = parent.line_height,
        Some(false) => s.line_height = init.line_height,
        None => {
            if let Some(Value::LineHeight(l)) = get(PropId::LineHeight) {
                s.line_height = match *l {
                    LineHeightSpec::Normal => LineHeight::Normal,
                    LineHeightSpec::Number(n) => {
                        LineHeight::Number((n * 1024.0).round().clamp(0.0, 1e9) as i32)
                    }
                    LineHeightSpec::Len(SpecLen::Percent(p)) => LineHeight::Length(px_to_lu(
                        p * f64::from(fs) / 100.0 / f64::from(LU_PER_PX),
                    )),
                    LineHeightSpec::Len(l) => match resolve_len(l, fs, root_font) {
                        Size::Length(v) => LineHeight::Length(v),
                        _ => LineHeight::Normal,
                    },
                };
            }
        }
    }

    // Colour: currentcolor on `color` means the parent's colour.
    match wide(PropId::Color) {
        Some(true) => s.color = parent.color,
        Some(false) => s.color = init.color,
        None => match get(PropId::Color) {
            Some(Value::Color(SpecColor::Rgba(c))) => s.color = *c,
            Some(Value::Color(SpecColor::CurrentColor)) => s.color = parent.color,
            _ => {}
        },
    }
    let own_color = s.color;
    let color_of = |p: PropId, initial: Rgba, inherited: Rgba| -> Rgba {
        match wide(p) {
            Some(true) => inherited,
            Some(false) => initial,
            None => match get(p) {
                Some(Value::Color(SpecColor::Rgba(c))) => *c,
                Some(Value::Color(SpecColor::CurrentColor)) => own_color,
                _ => initial,
            },
        }
    };
    s.background_color = color_of(
        PropId::BackgroundColor,
        Rgba::TRANSPARENT,
        parent.background_color,
    );

    let mut len_of = |p: PropId, initial: Size, inherited: Size| -> Size {
        match wide(p) {
            Some(true) => inherited,
            Some(false) => initial,
            None => match get(p) {
                Some(Value::Len(l)) => {
                    if let SpecLen::Px(v) = l
                        && v.abs() > MAX_LENGTH_PX
                    {
                        *clamped = true;
                    }
                    resolve_len(*l, fs, root_font)
                }
                _ => initial,
            },
        }
    };
    let margins = [
        PropId::MarginTop,
        PropId::MarginRight,
        PropId::MarginBottom,
        PropId::MarginLeft,
    ];
    let paddings = [
        PropId::PaddingTop,
        PropId::PaddingRight,
        PropId::PaddingBottom,
        PropId::PaddingLeft,
    ];
    let bws = [
        PropId::BorderTopWidth,
        PropId::BorderRightWidth,
        PropId::BorderBottomWidth,
        PropId::BorderLeftWidth,
    ];
    let bss = [
        PropId::BorderTopStyle,
        PropId::BorderRightStyle,
        PropId::BorderBottomStyle,
        PropId::BorderLeftStyle,
    ];
    let bcs = [
        PropId::BorderTopColor,
        PropId::BorderRightColor,
        PropId::BorderBottomColor,
        PropId::BorderLeftColor,
    ];
    for i in 0..4 {
        s.margin[i] = len_of(margins[i], Size::Length(0), parent.margin[i]);
        s.padding[i] = len_of(paddings[i], Size::Length(0), parent.padding[i]);
        let medium = Size::Length(3 * LU_PER_PX);
        let bw = len_of(bws[i], medium, Size::Length(parent.border_width[i]));
        s.border_width[i] = match bw {
            Size::Length(v) => v.max(0),
            _ => 3 * LU_PER_PX,
        };
    }
    s.width = len_of(PropId::Width, Size::Auto, parent.width);
    s.height = len_of(PropId::Height, Size::Auto, parent.height);
    s.min_width = len_of(PropId::MinWidth, Size::Auto, parent.min_width);
    s.min_height = len_of(PropId::MinHeight, Size::Auto, parent.min_height);
    s.max_width = len_of(PropId::MaxWidth, Size::None, parent.max_width);
    s.max_height = len_of(PropId::MaxHeight, Size::None, parent.max_height);
    for i in 0..4 {
        s.border_style[i] = match wide(bss[i]) {
            Some(true) => parent.border_style[i],
            Some(false) => BorderStyle::None,
            None => match get(bss[i]) {
                Some(Value::BorderStyle(b)) => *b,
                _ => BorderStyle::None,
            },
        };
        s.border_color[i] = color_of(bcs[i], own_color, parent.border_color[i]);
        if matches!(s.border_style[i], BorderStyle::None | BorderStyle::Hidden) {
            s.border_width[i] = 0;
        }
    }
    s
}

/// Computes styles for every element of a document with default limits.
pub fn compute_styles(doc: &Document) -> Styles {
    compute_styles_with(doc, &StyleLimits::default())
}

/// Computes styles for every element of a document.
pub fn compute_styles_with(doc: &Document, limits: &StyleLimits) -> Styles {
    let mut ctx = Ctx {
        diags: Vec::new(),
        total: 0,
        cap: limits.max_diagnostics,
        bytes_left: limits.max_css_bytes,
        limits: *limits,
        ua_decls: 0,
        author_selectors: 0,
    };
    let mut set = RuleSet::new();
    add_sheet(&mut set, UA_STYLESHEET, true, "ua", &mut ctx);
    ctx.ua_decls = set.decls.len();
    for (n, (id, text)) in doc.style_sheets().into_iter().enumerate() {
        if in_template(doc.node(id)) {
            continue;
        }
        let sheet = doc.node(id);
        if sheet
            .attr("type")
            .is_some_and(|t| !t.is_empty() && !t.eq_ignore_ascii_case("text/css"))
        {
            continue;
        }
        if let Some(media) = sheet.attr("media") {
            let (matches, unsupported) = screen_media(media);
            if unsupported {
                ctx.diag(
                    Severity::Unsupported,
                    "css-unsupported-media",
                    None,
                    format!("style #{}: only simple media types are evaluated", n + 1),
                );
            }
            if !matches {
                continue;
            }
        }
        let origin = format!("style #{}", n + 1);
        if text.len() > ctx.bytes_left {
            ctx.diag(
                Severity::Limit,
                "css-size-limit",
                None,
                format!(
                    "{origin}: {} bytes skipped, limit {}",
                    text.len(),
                    limits.max_css_bytes
                ),
            );
            ctx.bytes_left = 0;
            continue;
        }
        ctx.bytes_left -= text.len();
        add_sheet(&mut set, &text, false, &origin, &mut ctx);
    }
    let selector_count = ctx.author_selectors;
    let mut declaration_count = set.decls.len() - ctx.ua_decls;

    let n_nodes = doc.node_count();
    let mut by_node = vec![u32::MAX; n_nodes];
    let mut unique: Vec<ComputedStyle> = Vec::new();
    let mut intern: HashMap<ComputedStyle, u32> = HashMap::new();
    let mut root_font = 16 * LU_PER_PX;
    let initial = ComputedStyle::initial();
    let mut candidates: Vec<u32> = Vec::new();
    let mut matched: Vec<(Level, u32, u32, u32)> = Vec::new();
    let mut inline_decls: Vec<Decl> = Vec::new();
    let mut clamped_reported = false;

    let mut intern_style = |s: ComputedStyle, unique: &mut Vec<ComputedStyle>| -> u32 {
        if let Some(&i) = intern.get(&s) {
            return i;
        }
        let i = u32::try_from(unique.len()).unwrap_or(u32::MAX);
        intern.insert(s.clone(), i);
        unique.push(s);
        i
    };

    for node in doc.descendants(doc.root()) {
        let idx = node.id().index() as usize;
        match node.data() {
            NodeData::Text(_) => {
                if let Some(p) = node.parent() {
                    by_node[idx] = by_node[p.id().index() as usize];
                }
                continue;
            }
            NodeData::Element(_) => {}
            _ => continue,
        }
        let el = node.element().expect("element");
        let parent_idx = node
            .parent()
            .map(|p| by_node[p.id().index() as usize])
            .unwrap_or(u32::MAX);
        let parent_style = if parent_idx == u32::MAX {
            &initial
        } else {
            &unique[parent_idx as usize]
        };
        // Candidate rules from the buckets.
        candidates.clear();
        if let Some(id) = el.attr("id")
            && let Some(v) = set.by_id.get(id)
        {
            candidates.extend_from_slice(v);
        }
        if let Some(classes) = el.attr("class") {
            for c in classes.split([' ', '\t', '\n', '\r', '\x0C']) {
                if !c.is_empty()
                    && let Some(v) = set.by_class.get(c)
                {
                    candidates.extend_from_slice(v);
                }
            }
        }
        let lname;
        let tname = if el.namespace() == Namespace::Html {
            el.name()
        } else {
            lname = el.name().to_ascii_lowercase();
            lname.as_str()
        };
        if let Some(v) = set.by_type.get(tname) {
            candidates.extend_from_slice(v);
        }
        candidates.extend_from_slice(&set.universal);
        candidates.sort_unstable();
        candidates.dedup();
        matched.clear();
        for &ri in &candidates {
            let r = &set.rules[ri as usize];
            if !selector::matches(&r.selector, node) {
                continue;
            }
            for di in r.decls.clone() {
                let d = &set.decls[di as usize];
                let level = match (r.ua, d.important) {
                    (true, _) => Level::UaNormal,
                    (false, false) => Level::AuthorNormal,
                    (false, true) => Level::AuthorImportant,
                };
                matched.push((level, r.selector.specificity, r.order, di));
            }
        }
        // Inline style attribute (HTML elements only).
        inline_decls.clear();
        if el.namespace() == Namespace::Html
            && let Some(style_attr) = el.attr("style")
            && !in_template(node)
        {
            let origin = format!(
                "style attribute of <{}> (node #{})",
                el.name(),
                node.id().index()
            );
            if style_attr.len() > ctx.bytes_left {
                ctx.diag(Severity::Limit, "css-size-limit", None, origin);
            } else {
                ctx.bytes_left -= style_attr.len();
                let src = Source::new(style_attr);
                let mut deep = false;
                let values = css::component_values(&src, &mut deep);
                let mut errs = Vec::new();
                let raw = css::declarations(&values, &mut errs);
                decl_errors(&errs, &mut ctx, &src, &origin);
                let max = limits.max_declarations.saturating_sub(declaration_count);
                add_decls(&raw, &mut inline_decls, &mut ctx, Some(&src), &origin, max);
                declaration_count += inline_decls.len();
            }
        }
        matched.sort_unstable_by_key(|&(l, s, o, d)| (l, s, o, d));
        let mut cascaded: [Option<&Value>; PROP_COUNT] = [None; PROP_COUNT];
        // Normal author inline declarations sit between author normal rules
        // and author important rules; important inline ones win overall.
        let split = matched.partition_point(|m| m.0 <= Level::AuthorNormal);
        for m in &matched[..split] {
            let d = &set.decls[m.3 as usize];
            cascaded[d.prop as usize] = Some(&d.value);
        }
        for d in inline_decls.iter().filter(|d| !d.important) {
            cascaded[d.prop as usize] = Some(&d.value);
        }
        for m in &matched[split..] {
            let d = &set.decls[m.3 as usize];
            cascaded[d.prop as usize] = Some(&d.value);
        }
        for d in inline_decls.iter().filter(|d| d.important) {
            cascaded[d.prop as usize] = Some(&d.value);
        }
        let mut clamped = false;
        let style = compute(&cascaded, parent_style, root_font, &mut clamped);
        if clamped && !clamped_reported {
            clamped_reported = true;
            ctx.diag(
                Severity::Limit,
                "css-length-clamped",
                None,
                format!(
                    "a length on <{}> exceeded {MAX_LENGTH_PX} px and was clamped",
                    el.name()
                ),
            );
        }
        if parent_idx == u32::MAX
            || node
                .parent()
                .is_some_and(|p| matches!(p.data(), NodeData::Document))
        {
            root_font = style.font_size;
        }
        by_node[idx] = intern_style(style, &mut unique);
    }
    Styles {
        unique,
        by_node,
        doc_id: doc.id(),
        diagnostics: ctx.diags,
        diagnostic_total: ctx.total,
        selector_count,
        declaration_count,
    }
}

/// Parses a declaration list (the content of a `style` attribute) and
/// reports which declarations Dexter keeps, as `(property, value)` text
/// pairs. A debugging aid for tests and tools.
pub fn parse_declarations_for_test(text: &str) -> Vec<(String, String)> {
    let src = Source::new(text);
    let mut deep = false;
    let values = css::component_values(&src, &mut deep);
    let mut errs = Vec::new();
    css::declarations(&values, &mut errs)
        .into_iter()
        .filter(|d| properties::parse(&d.name, &d.value).is_ok())
        .map(|d| (d.name, css::to_text(&d.value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ua_sheet_parses_cleanly() {
        let mut set = RuleSet::new();
        let mut ctx = Ctx {
            diags: Vec::new(),
            total: 0,
            cap: 100,
            bytes_left: usize::MAX,
            limits: StyleLimits::default(),
            ua_decls: 0,
            author_selectors: 0,
        };
        add_sheet(&mut set, UA_STYLESHEET, true, "ua", &mut ctx);
        assert_eq!(ctx.total, 0, "{:?}", ctx.diags);
        assert!(set.rules.len() > 80);
    }

    #[test]
    fn px_to_lu_clamps_and_rounds() {
        assert_eq!(px_to_lu(1.0), 64);
        assert_eq!(px_to_lu(0.5), 32);
        assert_eq!(px_to_lu(1e30), (MAX_LENGTH_PX * 64.0) as i32);
        assert_eq!(px_to_lu(-1e30), -(MAX_LENGTH_PX * 64.0) as i32);
        assert_eq!(px_to_lu(f64::NAN), 0);
    }
}
