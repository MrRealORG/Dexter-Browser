//! Property value parsing (D04): turns a declaration's component values
//! into specified values for Dexter's longhand properties, expanding
//! shorthands. See `engine/README.md` for the supported subset.

use crate::css::{Cv, Token};
use crate::style::{BorderStyle, BoxSizing, Display, Overflow, Rgba, TextAlign, WhiteSpace};

/// Longhand properties Dexter computes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub(crate) enum PropId {
    Display,
    Color,
    BackgroundColor,
    FontSize,
    FontWeight,
    LineHeight,
    TextAlign,
    WhiteSpace,
    Overflow,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    BorderTopStyle,
    BorderRightStyle,
    BorderBottomStyle,
    BorderLeftStyle,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    Width,
    Height,
    MinWidth,
    MinHeight,
    MaxWidth,
    MaxHeight,
    BoxSizing,
    FontFamily,
}

/// Number of longhands.
pub(crate) const PROP_COUNT: usize = PropId::FontFamily as usize + 1;

const MARGINS: [PropId; 4] = [
    PropId::MarginTop,
    PropId::MarginRight,
    PropId::MarginBottom,
    PropId::MarginLeft,
];
const PADDINGS: [PropId; 4] = [
    PropId::PaddingTop,
    PropId::PaddingRight,
    PropId::PaddingBottom,
    PropId::PaddingLeft,
];
const BWIDTHS: [PropId; 4] = [
    PropId::BorderTopWidth,
    PropId::BorderRightWidth,
    PropId::BorderBottomWidth,
    PropId::BorderLeftWidth,
];
const BSTYLES: [PropId; 4] = [
    PropId::BorderTopStyle,
    PropId::BorderRightStyle,
    PropId::BorderBottomStyle,
    PropId::BorderLeftStyle,
];
const BCOLORS: [PropId; 4] = [
    PropId::BorderTopColor,
    PropId::BorderRightColor,
    PropId::BorderBottomColor,
    PropId::BorderLeftColor,
];

/// `inherit`, `initial`, `unset` (and `revert`, treated as `unset`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Wide {
    Inherit,
    Initial,
    Unset,
}

/// A length before it is resolved against fonts or a containing block.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SpecLen {
    Px(f64),
    Em(f64),
    Rem(f64),
    Percent(f64),
    Auto,
    /// `none` (max-width, max-height).
    None,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum SpecColor {
    Rgba(Rgba),
    CurrentColor,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum FontSizeSpec {
    Len(SpecLen),
    /// An absolute keyword, in CSS px.
    Absolute(f64),
    Smaller,
    Larger,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum FontWeightSpec {
    Absolute(u16),
    Bolder,
    Lighter,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum LineHeightSpec {
    Normal,
    Number(f64),
    Len(SpecLen),
}

/// A specified value for one longhand.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Value {
    Wide(Wide),
    Display(Display),
    Color(SpecColor),
    Len(SpecLen),
    FontSize(FontSizeSpec),
    FontWeight(FontWeightSpec),
    LineHeight(LineHeightSpec),
    TextAlign(TextAlign),
    WhiteSpace(WhiteSpace),
    Overflow(Overflow),
    BorderStyle(BorderStyle),
    BoxSizing(BoxSizing),
    /// Accepted for compatibility; Dexter 0.1 has one font.
    FontFamily(crate::Family),
}

/// Why a declaration was dropped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum PropError {
    /// Property name Dexter does not know (or does not support).
    Unknown,
    /// Value not valid for the property.
    Invalid,
    /// A valid value Dexter does not support; the reason is reported.
    Unsupported(&'static str),
}

/// Components of a value without whitespace.
fn parts(v: &[Cv]) -> Vec<&Cv> {
    v.iter().filter(|c| !c.is_ws()).collect()
}

fn ident(c: &Cv) -> Option<String> {
    match c.token() {
        Some(Token::Ident(s)) => Some(s.to_ascii_lowercase()),
        _ => None,
    }
}

fn wide(v: &[&Cv]) -> Option<Wide> {
    if v.len() != 1 {
        return None;
    }
    match ident(v[0])?.as_str() {
        "inherit" => Some(Wide::Inherit),
        "initial" => Some(Wide::Initial),
        "unset" | "revert" | "revert-layer" => Some(Wide::Unset),
        _ => None,
    }
}

/// Parses a length or percentage. `allow_negative` for margins.
fn length(c: &Cv, allow_negative: bool) -> Result<SpecLen, PropError> {
    let l = match c.token() {
        Some(Token::Number(v, _)) if *v == 0.0 => SpecLen::Px(0.0),
        Some(Token::Percentage(v)) => SpecLen::Percent(*v),
        Some(Token::Dimension(v, unit)) => {
            let v = *v;
            match unit.to_ascii_lowercase().as_str() {
                "px" => SpecLen::Px(v),
                "em" => SpecLen::Em(v),
                "rem" => SpecLen::Rem(v),
                // The deterministic font is monospace with an advance of
                // 0.5em, so `ch` and `ex` are both half an em.
                "ex" | "ch" => SpecLen::Em(v * 0.5),
                "pt" => SpecLen::Px(v * 4.0 / 3.0),
                "pc" => SpecLen::Px(v * 16.0),
                "in" => SpecLen::Px(v * 96.0),
                "cm" => SpecLen::Px(v * 96.0 / 2.54),
                "mm" => SpecLen::Px(v * 96.0 / 25.4),
                "q" => SpecLen::Px(v * 96.0 / 101.6),
                "vw" | "vh" | "vmin" | "vmax" | "svh" | "lvh" | "dvh" | "svw" | "lvw" | "dvw" => {
                    return Err(PropError::Unsupported("viewport units"));
                }
                _ => return Err(PropError::Invalid),
            }
        }
        Some(Token::Ident(s)) if s.eq_ignore_ascii_case("auto") => SpecLen::Auto,
        None if matches!(c, Cv::Function(n, _, _) if n.eq_ignore_ascii_case("calc") || n.eq_ignore_ascii_case("min") || n.eq_ignore_ascii_case("max") || n.eq_ignore_ascii_case("clamp") || n.eq_ignore_ascii_case("var")) =>
        {
            return Err(PropError::Unsupported(
                "calc(), min(), max(), clamp() and var()",
            ));
        }
        _ => return Err(PropError::Invalid),
    };
    if !allow_negative
        && let SpecLen::Px(v) | SpecLen::Em(v) | SpecLen::Rem(v) | SpecLen::Percent(v) = l
        && v < 0.0
    {
        return Err(PropError::Invalid);
    }
    Ok(l)
}

fn hex_digit(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

fn named_color(name: &str) -> Option<Rgba> {
    let (r, g, b) = match name {
        "black" => (0, 0, 0),
        "silver" => (0xc0, 0xc0, 0xc0),
        "gray" | "grey" => (0x80, 0x80, 0x80),
        "white" => (0xff, 0xff, 0xff),
        "maroon" => (0x80, 0, 0),
        "red" => (0xff, 0, 0),
        "purple" => (0x80, 0, 0x80),
        "fuchsia" | "magenta" => (0xff, 0, 0xff),
        "green" => (0, 0x80, 0),
        "lime" => (0, 0xff, 0),
        "olive" => (0x80, 0x80, 0),
        "yellow" => (0xff, 0xff, 0),
        "navy" => (0, 0, 0x80),
        "blue" => (0, 0, 0xff),
        "teal" => (0, 0x80, 0x80),
        "aqua" | "cyan" => (0, 0xff, 0xff),
        "orange" => (0xff, 0xa5, 0),
        "rebeccapurple" => (0x66, 0x33, 0x99),
        "transparent" => return Some(Rgba::TRANSPARENT),
        _ => return None,
    };
    Some(Rgba { r, g, b, a: 255 })
}

/// One colour channel from an `rgb()` argument.
fn channel(c: &Cv) -> Option<(u8, bool)> {
    match c.token()? {
        Token::Number(v, _) => Some(((v.clamp(0.0, 255.0)).round() as u8, false)),
        Token::Percentage(v) => Some(((v.clamp(0.0, 100.0) * 2.55).round() as u8, true)),
        _ => None,
    }
}

fn alpha(c: &Cv) -> Option<u8> {
    match c.token()? {
        Token::Number(v, _) => Some((v.clamp(0.0, 1.0) * 255.0).round() as u8),
        Token::Percentage(v) => Some((v.clamp(0.0, 100.0) * 2.55).round() as u8),
        _ => None,
    }
}

/// Parses a colour value.
pub(crate) fn color(c: &Cv) -> Result<SpecColor, PropError> {
    match c {
        Cv::Token(t) => match &t.token {
            Token::Hash(h, _) => {
                let b = h.as_bytes();
                let d: Option<Vec<u8>> = b.iter().map(|&x| hex_digit(x)).collect();
                let d = d.ok_or(PropError::Invalid)?;
                let rgba = match d.len() {
                    3 | 4 => Rgba {
                        r: d[0] * 17,
                        g: d[1] * 17,
                        b: d[2] * 17,
                        a: if d.len() == 4 { d[3] * 17 } else { 255 },
                    },
                    6 | 8 => Rgba {
                        r: d[0] << 4 | d[1],
                        g: d[2] << 4 | d[3],
                        b: d[4] << 4 | d[5],
                        a: if d.len() == 8 { d[6] << 4 | d[7] } else { 255 },
                    },
                    _ => return Err(PropError::Invalid),
                };
                Ok(SpecColor::Rgba(rgba))
            }
            Token::Ident(s) => {
                let s = s.to_ascii_lowercase();
                if s == "currentcolor" {
                    return Ok(SpecColor::CurrentColor);
                }
                named_color(&s)
                    .map(SpecColor::Rgba)
                    .ok_or(PropError::Unsupported(
                        "colour keyword outside Dexter's list (CSS 2.1 basic colours, orange, rebeccapurple, transparent, currentcolor)",
                    ))
            }
            _ => Err(PropError::Invalid),
        },
        Cv::Function(name, args, _) => {
            let n = name.to_ascii_lowercase();
            if n != "rgb" && n != "rgba" {
                return Err(PropError::Unsupported(
                    "colour function other than rgb()/rgba()",
                ));
            }
            let a = parts(args);
            // Legacy comma syntax or modern space syntax with `/ alpha`.
            let commas = a.iter().any(|c| matches!(c.token(), Some(Token::Comma)));
            let vals: Vec<&Cv> = if commas {
                let mut out = Vec::new();
                for (i, c) in a.iter().enumerate() {
                    if i % 2 == 1 {
                        if !matches!(c.token(), Some(Token::Comma)) {
                            return Err(PropError::Invalid);
                        }
                    } else {
                        out.push(*c);
                    }
                }
                if a.len().is_multiple_of(2) {
                    return Err(PropError::Invalid);
                }
                out
            } else {
                let mut out = Vec::new();
                let mut slash = false;
                for c in &a {
                    if matches!(c.token(), Some(Token::Delim('/'))) {
                        if slash || out.len() != 3 {
                            return Err(PropError::Invalid);
                        }
                        slash = true;
                    } else {
                        out.push(*c);
                    }
                }
                if slash && out.len() != 4 {
                    return Err(PropError::Invalid);
                }
                out
            };
            if vals.len() != 3 && vals.len() != 4 {
                return Err(PropError::Invalid);
            }
            let (r, pr) = channel(vals[0]).ok_or(PropError::Invalid)?;
            let (g, pg) = channel(vals[1]).ok_or(PropError::Invalid)?;
            let (b, pb) = channel(vals[2]).ok_or(PropError::Invalid)?;
            if commas && !(pr == pg && pg == pb) {
                return Err(PropError::Invalid);
            }
            let a = match vals.get(3) {
                Some(c) => alpha(c).ok_or(PropError::Invalid)?,
                None => 255,
            };
            Ok(SpecColor::Rgba(Rgba { r, g, b, a }))
        }
        Cv::Block(..) => Err(PropError::Invalid),
    }
}

fn one<'a>(v: &[&'a Cv]) -> Result<&'a Cv, PropError> {
    if v.len() == 1 {
        Ok(v[0])
    } else {
        Err(PropError::Invalid)
    }
}

fn display(s: &str) -> Option<Display> {
    Some(match s {
        "block" => Display::Block,
        "inline" => Display::Inline,
        "list-item" => Display::ListItem,
        "none" => Display::None,
        "inline-block" => Display::InlineBlock,
        "flow-root" => Display::FlowRoot,
        "contents" => Display::Contents,
        "flex" => Display::Flex,
        "inline-flex" => Display::InlineFlex,
        "grid" => Display::Grid,
        "inline-grid" => Display::InlineGrid,
        "table" => Display::Table,
        "inline-table" => Display::InlineTable,
        "table-row-group" => Display::TableRowGroup,
        "table-header-group" => Display::TableHeaderGroup,
        "table-footer-group" => Display::TableFooterGroup,
        "table-row" => Display::TableRow,
        "table-cell" => Display::TableCell,
        "table-column-group" => Display::TableColumnGroup,
        "table-column" => Display::TableColumn,
        "table-caption" => Display::TableCaption,
        _ => return None,
    })
}

fn border_style(s: &str) -> Option<BorderStyle> {
    Some(match s {
        "none" => BorderStyle::None,
        "hidden" => BorderStyle::Hidden,
        "solid" => BorderStyle::Solid,
        "dashed" => BorderStyle::Dashed,
        "dotted" => BorderStyle::Dotted,
        "double" => BorderStyle::Double,
        "groove" => BorderStyle::Groove,
        "ridge" => BorderStyle::Ridge,
        "inset" => BorderStyle::Inset,
        "outset" => BorderStyle::Outset,
        _ => return None,
    })
}

fn border_width(c: &Cv) -> Result<SpecLen, PropError> {
    if let Some(k) = ident(c) {
        return match k.as_str() {
            "thin" => Ok(SpecLen::Px(1.0)),
            "medium" => Ok(SpecLen::Px(3.0)),
            "thick" => Ok(SpecLen::Px(5.0)),
            _ => Err(PropError::Invalid),
        };
    }
    match length(c, false)? {
        SpecLen::Percent(_) | SpecLen::Auto | SpecLen::None => Err(PropError::Invalid),
        l => Ok(l),
    }
}

/// Expands 1–4 values to top, right, bottom, left.
fn four<T: Clone>(v: Vec<T>) -> Result<[T; 4], PropError> {
    Ok(match v.len() {
        1 => [v[0].clone(), v[0].clone(), v[0].clone(), v[0].clone()],
        2 => [v[0].clone(), v[1].clone(), v[0].clone(), v[1].clone()],
        3 => [v[0].clone(), v[1].clone(), v[2].clone(), v[1].clone()],
        4 => [v[0].clone(), v[1].clone(), v[2].clone(), v[3].clone()],
        _ => return Err(PropError::Invalid),
    })
}

fn sides(props: [PropId; 4], vals: [Value; 4]) -> Vec<(PropId, Value)> {
    props.into_iter().zip(vals).collect()
}

/// `border` and `border-<side>`: width, style and colour in any order.
fn border_side(v: &[&Cv]) -> Result<(Value, Value, Value), PropError> {
    let (mut w, mut s, mut c) = (None, None, None);
    if v.is_empty() || v.len() > 3 {
        return Err(PropError::Invalid);
    }
    for x in v {
        if s.is_none()
            && let Some(st) = ident(x).as_deref().and_then(border_style)
        {
            s = Some(st);
            continue;
        }
        if w.is_none()
            && let Ok(l) = border_width(x)
        {
            w = Some(l);
            continue;
        }
        if c.is_none()
            && let Ok(col) = color(x)
        {
            c = Some(col);
            continue;
        }
        return Err(PropError::Invalid);
    }
    Ok((
        Value::Len(w.unwrap_or(SpecLen::Px(3.0))),
        Value::BorderStyle(s.unwrap_or(BorderStyle::None)),
        Value::Color(c.unwrap_or(SpecColor::CurrentColor)),
    ))
}

/// Parses one declaration into longhand values.
pub(crate) fn parse(name: &str, value: &[Cv]) -> Result<Vec<(PropId, Value)>, PropError> {
    let v = parts(value);
    if v.is_empty() {
        return Err(PropError::Invalid);
    }
    let longhands: &[PropId] = match name {
        "margin" => &MARGINS,
        "padding" => &PADDINGS,
        "border-width" => &BWIDTHS,
        "border-style" => &BSTYLES,
        "border-color" => &BCOLORS,
        "border" => &[
            PropId::BorderTopWidth,
            PropId::BorderRightWidth,
            PropId::BorderBottomWidth,
            PropId::BorderLeftWidth,
            PropId::BorderTopStyle,
            PropId::BorderRightStyle,
            PropId::BorderBottomStyle,
            PropId::BorderLeftStyle,
            PropId::BorderTopColor,
            PropId::BorderRightColor,
            PropId::BorderBottomColor,
            PropId::BorderLeftColor,
        ],
        "border-top" => &[
            PropId::BorderTopWidth,
            PropId::BorderTopStyle,
            PropId::BorderTopColor,
        ],
        "border-right" => &[
            PropId::BorderRightWidth,
            PropId::BorderRightStyle,
            PropId::BorderRightColor,
        ],
        "border-bottom" => &[
            PropId::BorderBottomWidth,
            PropId::BorderBottomStyle,
            PropId::BorderBottomColor,
        ],
        "border-left" => &[
            PropId::BorderLeftWidth,
            PropId::BorderLeftStyle,
            PropId::BorderLeftColor,
        ],
        "background" => &[PropId::BackgroundColor],
        _ => &[],
    };
    if !longhands.is_empty() {
        if let Some(w) = wide(&v) {
            return Ok(longhands.iter().map(|&p| (p, Value::Wide(w))).collect());
        }
        return match name {
            "margin" => {
                let ls = v
                    .iter()
                    .map(|c| length(c, true).map(Value::Len))
                    .collect::<Result<Vec<_>, _>>()?;
                if ls.contains(&Value::Len(SpecLen::None)) {
                    return Err(PropError::Invalid);
                }
                Ok(sides(MARGINS, four(ls)?))
            }
            "padding" => {
                let ls = v
                    .iter()
                    .map(|c| match length(c, false)? {
                        SpecLen::Auto | SpecLen::None => Err(PropError::Invalid),
                        l => Ok(Value::Len(l)),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(sides(PADDINGS, four(ls)?))
            }
            "border-width" => {
                let ls = v
                    .iter()
                    .map(|c| border_width(c).map(Value::Len))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(sides(BWIDTHS, four(ls)?))
            }
            "border-style" => {
                let ls = v
                    .iter()
                    .map(|c| {
                        ident(c)
                            .as_deref()
                            .and_then(border_style)
                            .map(Value::BorderStyle)
                            .ok_or(PropError::Invalid)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(sides(BSTYLES, four(ls)?))
            }
            "border-color" => {
                let ls = v
                    .iter()
                    .map(|c| color(c).map(Value::Color))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(sides(BCOLORS, four(ls)?))
            }
            "border" => {
                let (w, s, c) = border_side(&v)?;
                let mut out = Vec::new();
                for p in BWIDTHS {
                    out.push((p, w.clone()));
                }
                for p in BSTYLES {
                    out.push((p, s.clone()));
                }
                for p in BCOLORS {
                    out.push((p, c.clone()));
                }
                Ok(out)
            }
            "background" => {
                // Only the colour layer: `background: <color>` or `none`.
                let mut col = None;
                for c in &v {
                    if ident(c).as_deref() == Some("none") {
                        continue;
                    }
                    match color(c) {
                        Ok(x) if col.is_none() => col = Some(x),
                        _ => {
                            return Err(PropError::Unsupported(
                                "background other than a single colour",
                            ));
                        }
                    }
                }
                Ok(vec![(
                    PropId::BackgroundColor,
                    Value::Color(col.unwrap_or(SpecColor::Rgba(Rgba::TRANSPARENT))),
                )])
            }
            _ => {
                let (w, s, c) = border_side(&v)?;
                Ok(vec![
                    (longhands[0], w),
                    (longhands[1], s),
                    (longhands[2], c),
                ])
            }
        };
    }
    let prop = match name {
        "display" => PropId::Display,
        "color" => PropId::Color,
        "background-color" => PropId::BackgroundColor,
        "font-size" => PropId::FontSize,
        "font-weight" => PropId::FontWeight,
        "line-height" => PropId::LineHeight,
        "text-align" => PropId::TextAlign,
        "white-space" => PropId::WhiteSpace,
        "overflow" => PropId::Overflow,
        "margin-top" => PropId::MarginTop,
        "margin-right" => PropId::MarginRight,
        "margin-bottom" => PropId::MarginBottom,
        "margin-left" => PropId::MarginLeft,
        "padding-top" => PropId::PaddingTop,
        "padding-right" => PropId::PaddingRight,
        "padding-bottom" => PropId::PaddingBottom,
        "padding-left" => PropId::PaddingLeft,
        "border-top-width" => PropId::BorderTopWidth,
        "border-right-width" => PropId::BorderRightWidth,
        "border-bottom-width" => PropId::BorderBottomWidth,
        "border-left-width" => PropId::BorderLeftWidth,
        "border-top-style" => PropId::BorderTopStyle,
        "border-right-style" => PropId::BorderRightStyle,
        "border-bottom-style" => PropId::BorderBottomStyle,
        "border-left-style" => PropId::BorderLeftStyle,
        "border-top-color" => PropId::BorderTopColor,
        "border-right-color" => PropId::BorderRightColor,
        "border-bottom-color" => PropId::BorderBottomColor,
        "border-left-color" => PropId::BorderLeftColor,
        "width" => PropId::Width,
        "height" => PropId::Height,
        "min-width" => PropId::MinWidth,
        "min-height" => PropId::MinHeight,
        "max-width" => PropId::MaxWidth,
        "max-height" => PropId::MaxHeight,
        "box-sizing" => PropId::BoxSizing,
        "font-family" => PropId::FontFamily,
        _ => return Err(PropError::Unknown),
    };
    if let Some(w) = wide(&v) {
        return Ok(vec![(prop, Value::Wide(w))]);
    }
    let val = match prop {
        PropId::Display => {
            let c = one(&v)?;
            Value::Display(
                ident(c)
                    .as_deref()
                    .and_then(display)
                    .ok_or(PropError::Invalid)?,
            )
        }
        PropId::Color
        | PropId::BackgroundColor
        | PropId::BorderTopColor
        | PropId::BorderRightColor
        | PropId::BorderBottomColor
        | PropId::BorderLeftColor => Value::Color(color(one(&v)?)?),
        PropId::FontSize => {
            let c = one(&v)?;
            if let Some(k) = ident(c) {
                Value::FontSize(match k.as_str() {
                    "xx-small" => FontSizeSpec::Absolute(9.0),
                    "x-small" => FontSizeSpec::Absolute(10.0),
                    "small" => FontSizeSpec::Absolute(13.0),
                    "medium" => FontSizeSpec::Absolute(16.0),
                    "large" => FontSizeSpec::Absolute(18.0),
                    "x-large" => FontSizeSpec::Absolute(24.0),
                    "xx-large" => FontSizeSpec::Absolute(32.0),
                    "xxx-large" => FontSizeSpec::Absolute(48.0),
                    "smaller" => FontSizeSpec::Smaller,
                    "larger" => FontSizeSpec::Larger,
                    _ => return Err(PropError::Invalid),
                })
            } else {
                match length(c, false)? {
                    SpecLen::Auto | SpecLen::None => return Err(PropError::Invalid),
                    l => Value::FontSize(FontSizeSpec::Len(l)),
                }
            }
        }
        PropId::FontWeight => {
            let c = one(&v)?;
            Value::FontWeight(match (ident(c).as_deref(), c.token()) {
                (Some("normal"), _) => FontWeightSpec::Absolute(400),
                (Some("bold"), _) => FontWeightSpec::Absolute(700),
                (Some("bolder"), _) => FontWeightSpec::Bolder,
                (Some("lighter"), _) => FontWeightSpec::Lighter,
                (None, Some(Token::Number(n, _))) if (1.0..=1000.0).contains(n) => {
                    FontWeightSpec::Absolute(n.round() as u16)
                }
                _ => return Err(PropError::Invalid),
            })
        }
        PropId::LineHeight => {
            let c = one(&v)?;
            Value::LineHeight(match c.token() {
                Some(Token::Ident(s)) if s.eq_ignore_ascii_case("normal") => LineHeightSpec::Normal,
                Some(Token::Number(n, _)) if *n >= 0.0 => LineHeightSpec::Number(*n),
                _ => match length(c, false)? {
                    SpecLen::Auto | SpecLen::None => return Err(PropError::Invalid),
                    l => LineHeightSpec::Len(l),
                },
            })
        }
        PropId::TextAlign => {
            let c = one(&v)?;
            Value::TextAlign(match ident(c).as_deref() {
                Some("left" | "start") => TextAlign::Left,
                Some("right" | "end") => TextAlign::Right,
                Some("center") => TextAlign::Center,
                Some("justify") => TextAlign::Justify,
                _ => return Err(PropError::Invalid),
            })
        }
        PropId::WhiteSpace => {
            let c = one(&v)?;
            Value::WhiteSpace(match ident(c).as_deref() {
                Some("normal") => WhiteSpace::Normal,
                Some("nowrap") => WhiteSpace::NoWrap,
                Some("pre") => WhiteSpace::Pre,
                Some("pre-wrap") => WhiteSpace::PreWrap,
                Some("pre-line") => WhiteSpace::PreLine,
                Some("break-spaces") => return Err(PropError::Unsupported("break-spaces")),
                _ => return Err(PropError::Invalid),
            })
        }
        PropId::Overflow => {
            let kw = |c: &Cv| match ident(c).as_deref() {
                Some("visible") => Ok(Overflow::Visible),
                Some("hidden") => Ok(Overflow::Hidden),
                Some("clip") => Ok(Overflow::Clip),
                Some("scroll") => Ok(Overflow::Scroll),
                Some("auto") => Ok(Overflow::Auto),
                _ => Err(PropError::Invalid),
            };
            match v.len() {
                1 => Value::Overflow(kw(v[0])?),
                2 => {
                    let (a, b) = (kw(v[0])?, kw(v[1])?);
                    if a != b {
                        return Err(PropError::Unsupported("different overflow per axis"));
                    }
                    Value::Overflow(a)
                }
                _ => return Err(PropError::Invalid),
            }
        }
        PropId::MarginTop | PropId::MarginRight | PropId::MarginBottom | PropId::MarginLeft => {
            Value::Len(length(one(&v)?, true)?)
        }
        PropId::PaddingTop | PropId::PaddingRight | PropId::PaddingBottom | PropId::PaddingLeft => {
            match length(one(&v)?, false)? {
                SpecLen::Auto | SpecLen::None => return Err(PropError::Invalid),
                l => Value::Len(l),
            }
        }
        PropId::BorderTopWidth
        | PropId::BorderRightWidth
        | PropId::BorderBottomWidth
        | PropId::BorderLeftWidth => Value::Len(border_width(one(&v)?)?),
        PropId::BorderTopStyle
        | PropId::BorderRightStyle
        | PropId::BorderBottomStyle
        | PropId::BorderLeftStyle => Value::BorderStyle(
            ident(one(&v)?)
                .as_deref()
                .and_then(border_style)
                .ok_or(PropError::Invalid)?,
        ),
        PropId::Width | PropId::Height => {
            let c = one(&v)?;
            if let Some(k) = ident(c)
                && matches!(
                    k.as_str(),
                    "min-content" | "max-content" | "fit-content" | "stretch"
                )
            {
                return Err(PropError::Unsupported("intrinsic size keywords"));
            }
            match length(c, false)? {
                SpecLen::None => return Err(PropError::Invalid),
                l => Value::Len(l),
            }
        }
        PropId::MinWidth | PropId::MinHeight => match length(one(&v)?, false)? {
            SpecLen::None => return Err(PropError::Invalid),
            l => Value::Len(l),
        },
        PropId::MaxWidth | PropId::MaxHeight => {
            let c = one(&v)?;
            if ident(c).as_deref() == Some("none") {
                Value::Len(SpecLen::None)
            } else {
                match length(c, false)? {
                    SpecLen::Auto => return Err(PropError::Invalid),
                    l => Value::Len(l),
                }
            }
        }
        PropId::BoxSizing => Value::BoxSizing(match ident(one(&v)?).as_deref() {
            Some("content-box") => BoxSizing::ContentBox,
            Some("border-box") => BoxSizing::BorderBox,
            _ => return Err(PropError::Invalid),
        }),
        PropId::FontFamily => {
            let mut selected = None;
            for c in &v {
                if let Some(Token::Ident(name) | Token::Str(name)) = c.token() {
                    selected = match name.to_ascii_lowercase().as_str() {
                        "serif" | "times" | "times new roman" | "georgia" => {
                            Some(crate::Family::Serif)
                        }
                        "sans-serif" | "arial" | "helvetica" | "system-ui" | "segoe ui"
                        | "verdana" => Some(crate::Family::Sans),
                        "monospace" | "courier" | "courier new" | "consolas" => {
                            Some(crate::Family::Mono)
                        }
                        _ => None,
                    };
                    if selected.is_some() {
                        break;
                    }
                }
            }
            Value::FontFamily(selected.unwrap_or_default())
        }
    };
    Ok(vec![(prop, val)])
}
