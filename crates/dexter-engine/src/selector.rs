//! Selectors (D04): parsing, specificity and matching.
//!
//! Supported: type, universal, `#id`, `.class`, attribute selectors
//! (`[a]`, `[a=v]`, `[a~=v]`, `[a|=v]`, `[a^=v]`, `[a$=v]`, `[a*=v]`, with an
//! optional `i` or `s` flag), the pseudo-classes `:root`, `:first-child`,
//! `:last-child`, `:only-child` and `:empty`, compound selectors, the
//! descendant, child (`>`), next-sibling (`+`) and subsequent-sibling (`~`)
//! combinators, and selector lists. Anything else (pseudo-elements, other
//! pseudo-classes, namespaces) makes the whole rule unsupported, as an
//! invalid selector would under the CSS rules for selector lists.
//!
//! Matching runs right to left with the "restart" results used by Servo's
//! selector engine, so a failed descendant or sibling search is never
//! repeated from a position that cannot succeed. Selectors have at most
//! [`MAX_COMPOUNDS`] compounds, which also bounds the recursion.

use crate::css::{Cv, Token};
use crate::dom::{Namespace, NodeData, NodeRef};

/// Maximum compound selectors in one complex selector.
pub const MAX_COMPOUNDS: usize = 32;

/// How two compound selectors are related.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    NextSibling,
    LaterSibling,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Simple {
    /// Local name as written (compared ASCII case-insensitively for HTML
    /// elements).
    Type(String),
    Universal,
    Id(String),
    Class(String),
    Attr {
        /// Attribute name, ASCII-lowercased.
        name: String,
        op: AttrOp,
        value: String,
        ignore_case: bool,
    },
    Root,
    FirstChild,
    LastChild,
    OnlyChild,
    Empty,
}

/// One compound selector and the combinator to the compound on its left.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Compound {
    pub(crate) simples: Vec<Simple>,
    pub(crate) left: Option<Combinator>,
}

/// A complex selector. `compounds[0]` is the subject (rightmost).
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Selector {
    pub(crate) compounds: Vec<Compound>,
    /// Specificity packed as `ids << 20 | classes << 10 | types`, each part
    /// saturating at 1023.
    pub(crate) specificity: u32,
}

/// Why a selector list was rejected.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SelectorError {
    /// Syntax error.
    Invalid,
    /// Valid syntax Dexter does not support; the name is reported.
    Unsupported(String),
    /// More than [`MAX_COMPOUNDS`] compounds.
    TooComplex,
}

struct P<'a> {
    v: &'a [Cv],
    i: usize,
}

impl<'a> P<'a> {
    fn peek(&self) -> Option<&'a Cv> {
        self.v.get(self.i)
    }
    fn tok(&self) -> Option<&'a Token> {
        self.peek().and_then(Cv::token)
    }
    fn skip_ws(&mut self) -> bool {
        let start = self.i;
        while self.peek().is_some_and(Cv::is_ws) {
            self.i += 1;
        }
        self.i > start
    }
}

/// Parses a selector list from a rule prelude.
pub(crate) fn parse_list(prelude: &[Cv]) -> Result<Vec<Selector>, SelectorError> {
    let mut out = Vec::new();
    for part in prelude.split(|v| matches!(v.token(), Some(Token::Comma))) {
        out.push(parse_complex(part)?);
    }
    Ok(out)
}

fn parse_complex(v: &[Cv]) -> Result<Selector, SelectorError> {
    let mut p = P { v, i: 0 };
    p.skip_ws();
    // Left to right first, then reversed.
    let mut list: Vec<(Vec<Simple>, Option<Combinator>)> = Vec::new();
    let mut pending: Option<Combinator> = None;
    loop {
        let compound = parse_compound(&mut p)?;
        if compound.is_empty() {
            return Err(SelectorError::Invalid);
        }
        list.push((compound, pending.take()));
        if list.len() > MAX_COMPOUNDS {
            return Err(SelectorError::TooComplex);
        }
        let ws = p.skip_ws();
        match p.tok() {
            None => break,
            Some(Token::Delim('>')) => {
                p.i += 1;
                pending = Some(Combinator::Child);
            }
            Some(Token::Delim('+')) => {
                p.i += 1;
                pending = Some(Combinator::NextSibling);
            }
            Some(Token::Delim('~')) => {
                p.i += 1;
                pending = Some(Combinator::LaterSibling);
            }
            Some(_) if ws => pending = Some(Combinator::Descendant),
            Some(_) => return Err(SelectorError::Invalid),
        }
        p.skip_ws();
        if p.peek().is_none() {
            return Err(SelectorError::Invalid);
        }
    }
    let (mut ids, mut classes, mut types) = (0u32, 0u32, 0u32);
    for (simples, _) in &list {
        for s in simples {
            match s {
                Simple::Id(_) => ids += 1,
                Simple::Class(_)
                | Simple::Attr { .. }
                | Simple::Root
                | Simple::FirstChild
                | Simple::LastChild
                | Simple::OnlyChild
                | Simple::Empty => classes += 1,
                Simple::Type(_) => types += 1,
                Simple::Universal => {}
            }
        }
    }
    let specificity = ids.min(1023) << 20 | classes.min(1023) << 10 | types.min(1023);
    // Reverse: subject first. The combinator stored with compound k (to
    // its left) is the one that preceded it in source order.
    let n = list.len();
    let mut compounds = Vec::with_capacity(n);
    for k in (0..n).rev() {
        let left = if k > 0 { list[k].1 } else { None };
        compounds.push(Compound {
            simples: std::mem::take(&mut list[k].0),
            left,
        });
    }
    Ok(Selector {
        compounds,
        specificity,
    })
}

fn ident_after(p: &mut P<'_>) -> Result<String, SelectorError> {
    match p.tok() {
        Some(Token::Ident(s)) => {
            p.i += 1;
            Ok(s.clone())
        }
        _ => Err(SelectorError::Invalid),
    }
}

fn parse_compound(p: &mut P<'_>) -> Result<Vec<Simple>, SelectorError> {
    let mut out = Vec::new();
    match p.tok() {
        Some(Token::Ident(s)) => {
            p.i += 1;
            out.push(Simple::Type(s.clone()));
        }
        Some(Token::Delim('*')) => {
            p.i += 1;
            out.push(Simple::Universal);
        }
        _ => {}
    }
    if matches!(p.tok(), Some(Token::Delim('|'))) {
        return Err(SelectorError::Unsupported("namespace prefix".into()));
    }
    loop {
        match p.peek() {
            Some(Cv::Token(t)) => match &t.token {
                Token::Hash(name, true) => {
                    p.i += 1;
                    out.push(Simple::Id(name.clone()));
                }
                Token::Hash(_, false) => return Err(SelectorError::Invalid),
                Token::Delim('.') => {
                    p.i += 1;
                    out.push(Simple::Class(ident_after(p)?));
                }
                Token::Colon => {
                    p.i += 1;
                    if matches!(p.tok(), Some(Token::Colon)) {
                        p.i += 1;
                        let name = match p.peek() {
                            Some(Cv::Token(t)) => match &t.token {
                                Token::Ident(n) => n.clone(),
                                _ => return Err(SelectorError::Invalid),
                            },
                            Some(Cv::Function(n, _, _)) => n.clone(),
                            _ => return Err(SelectorError::Invalid),
                        };
                        return Err(SelectorError::Unsupported(format!("::{name}")));
                    }
                    match p.peek() {
                        Some(Cv::Token(t)) => match &t.token {
                            Token::Ident(n) => {
                                p.i += 1;
                                let s = match n.to_ascii_lowercase().as_str() {
                                    "root" => Simple::Root,
                                    "first-child" => Simple::FirstChild,
                                    "last-child" => Simple::LastChild,
                                    "only-child" => Simple::OnlyChild,
                                    "empty" => Simple::Empty,
                                    other => {
                                        return Err(SelectorError::Unsupported(format!(
                                            ":{other}"
                                        )));
                                    }
                                };
                                out.push(s);
                            }
                            _ => return Err(SelectorError::Invalid),
                        },
                        Some(Cv::Function(n, _, _)) => {
                            return Err(SelectorError::Unsupported(format!(":{n}()")));
                        }
                        _ => return Err(SelectorError::Invalid),
                    }
                }
                _ => break,
            },
            Some(Cv::Block(Token::LBracket, inner, _)) => {
                p.i += 1;
                out.push(parse_attr(inner)?);
            }
            _ => break,
        }
    }
    Ok(out)
}

fn parse_attr(v: &[Cv]) -> Result<Simple, SelectorError> {
    let mut p = P { v, i: 0 };
    p.skip_ws();
    let name = ident_after(&mut p)?.to_ascii_lowercase();
    if matches!(p.tok(), Some(Token::Delim('|')))
        && !matches!(
            p.v.get(p.i + 1).and_then(Cv::token),
            Some(Token::Delim('='))
        )
    {
        return Err(SelectorError::Unsupported("namespace prefix".into()));
    }
    p.skip_ws();
    if p.peek().is_none() {
        return Ok(Simple::Attr {
            name,
            op: AttrOp::Exists,
            value: String::new(),
            ignore_case: false,
        });
    }
    let op = match p.tok() {
        Some(Token::Delim('=')) => {
            p.i += 1;
            AttrOp::Equals
        }
        Some(Token::Delim(c @ ('~' | '|' | '^' | '$' | '*'))) => {
            let c = *c;
            p.i += 1;
            if !matches!(p.tok(), Some(Token::Delim('='))) {
                return Err(SelectorError::Invalid);
            }
            p.i += 1;
            match c {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                _ => AttrOp::Substring,
            }
        }
        _ => return Err(SelectorError::Invalid),
    };
    p.skip_ws();
    let value = match p.tok() {
        Some(Token::Ident(s) | Token::Str(s)) => s.clone(),
        _ => return Err(SelectorError::Invalid),
    };
    p.i += 1;
    p.skip_ws();
    let mut ignore_case = false;
    if let Some(Token::Ident(f)) = p.tok() {
        match f.to_ascii_lowercase().as_str() {
            "i" => ignore_case = true,
            "s" => {}
            _ => return Err(SelectorError::Invalid),
        }
        p.i += 1;
        p.skip_ws();
    }
    if p.peek().is_some() {
        return Err(SelectorError::Invalid);
    }
    Ok(Simple::Attr {
        name,
        op,
        value,
        ignore_case,
    })
}

fn prev_element<'a>(n: NodeRef<'a>) -> Option<NodeRef<'a>> {
    let mut c = n.prev_sibling();
    while let Some(x) = c {
        if x.element().is_some() {
            return Some(x);
        }
        c = x.prev_sibling();
    }
    None
}

fn next_element<'a>(n: NodeRef<'a>) -> Option<NodeRef<'a>> {
    let mut c = n.next_sibling();
    while let Some(x) = c {
        if x.element().is_some() {
            return Some(x);
        }
        c = x.next_sibling();
    }
    None
}

fn parent_element<'a>(n: NodeRef<'a>) -> Option<NodeRef<'a>> {
    n.parent().filter(|p| p.element().is_some())
}

fn eq_case(a: &str, b: &str, ignore: bool) -> bool {
    if ignore {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn find_case(hay: &str, needle: &str, ignore: bool) -> bool {
    if ignore {
        hay.to_ascii_lowercase()
            .contains(&needle.to_ascii_lowercase())
    } else {
        hay.contains(needle)
    }
}

fn is_ascii_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0C')
}

/// Does `el` have this class? (Classes are case-sensitive.)
pub(crate) fn has_class(el: NodeRef<'_>, class: &str) -> bool {
    el.attr("class")
        .is_some_and(|c| c.split(is_ascii_ws).any(|x| x == class))
}

fn matches_simple(s: &Simple, el: NodeRef<'_>) -> bool {
    let Some(e) = el.element() else {
        return false;
    };
    match s {
        Simple::Universal => true,
        Simple::Type(name) => {
            if e.namespace() == Namespace::Html {
                e.name().eq_ignore_ascii_case(name)
            } else {
                e.name() == name
            }
        }
        Simple::Id(id) => e.attr("id") == Some(id.as_str()),
        Simple::Class(c) => has_class(el, c),
        Simple::Attr {
            name,
            op,
            value,
            ignore_case,
        } => {
            let Some(v) = e.attr(name) else {
                return false;
            };
            let ic = *ignore_case;
            match op {
                AttrOp::Exists => true,
                AttrOp::Equals => eq_case(v, value, ic),
                AttrOp::Includes => {
                    !value.is_empty()
                        && !value.contains(is_ascii_ws)
                        && v.split(is_ascii_ws).any(|w| eq_case(w, value, ic))
                }
                AttrOp::DashMatch => {
                    eq_case(v, value, ic)
                        || (v.len() > value.len()
                            && v.as_bytes()[value.len()] == b'-'
                            && v.is_char_boundary(value.len())
                            && eq_case(&v[..value.len()], value, ic))
                }
                AttrOp::Prefix => {
                    !value.is_empty()
                        && v.len() >= value.len()
                        && v.is_char_boundary(value.len())
                        && eq_case(&v[..value.len()], value, ic)
                }
                AttrOp::Suffix => {
                    !value.is_empty()
                        && v.len() >= value.len()
                        && v.is_char_boundary(v.len() - value.len())
                        && eq_case(&v[v.len() - value.len()..], value, ic)
                }
                AttrOp::Substring => !value.is_empty() && find_case(v, value, ic),
            }
        }
        Simple::Root => el
            .parent()
            .is_some_and(|p| matches!(p.data(), NodeData::Document)),
        Simple::FirstChild => parent_element(el).is_some() && prev_element(el).is_none(),
        Simple::LastChild => parent_element(el).is_some() && next_element(el).is_none(),
        Simple::OnlyChild => {
            parent_element(el).is_some() && prev_element(el).is_none() && next_element(el).is_none()
        }
        Simple::Empty => el
            .children()
            .all(|c| matches!(c.data(), NodeData::Comment(_))),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MatchResult {
    Matched,
    RestartFromClosestLaterSibling,
    RestartFromClosestDescendant,
    NotMatchedGlobally,
}

fn step(comb: Combinator, e: NodeRef<'_>) -> Option<NodeRef<'_>> {
    match comb {
        Combinator::Child | Combinator::Descendant => parent_element(e),
        Combinator::NextSibling | Combinator::LaterSibling => prev_element(e),
    }
}

fn match_from(sel: &Selector, k: usize, el: NodeRef<'_>) -> MatchResult {
    let c = &sel.compounds[k];
    if !c.simples.iter().all(|s| matches_simple(s, el)) {
        return MatchResult::RestartFromClosestLaterSibling;
    }
    let Some(comb) = c.left else {
        return MatchResult::Matched;
    };
    let not_found = match comb {
        Combinator::NextSibling | Combinator::LaterSibling => {
            MatchResult::RestartFromClosestDescendant
        }
        Combinator::Child | Combinator::Descendant => MatchResult::NotMatchedGlobally,
    };
    let mut next = step(comb, el);
    loop {
        let Some(cand) = next else {
            return not_found;
        };
        let r = match_from(sel, k + 1, cand);
        match (r, comb) {
            (MatchResult::Matched, _)
            | (MatchResult::NotMatchedGlobally, _)
            | (_, Combinator::NextSibling) => return r,
            (_, Combinator::Child) => return MatchResult::RestartFromClosestDescendant,
            (MatchResult::RestartFromClosestDescendant, Combinator::LaterSibling) => return r,
            _ => {}
        }
        next = step(comb, cand);
    }
}

/// Does `el` match the selector?
pub(crate) fn matches(sel: &Selector, el: NodeRef<'_>) -> bool {
    el.element().is_some() && match_from(sel, 0, el) == MatchResult::Matched
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::{Source, component_values};

    fn sel(s: &str) -> Result<Vec<Selector>, SelectorError> {
        let src = Source::new(s);
        let mut d = false;
        parse_list(&component_values(&src, &mut d))
    }

    #[test]
    fn specificity() {
        assert_eq!(sel("div").unwrap()[0].specificity, 1);
        assert_eq!(sel(".band").unwrap()[0].specificity, 1 << 10);
        assert_eq!(
            sel("#a .b > p[x]").unwrap()[0].specificity,
            (1 << 20) | (2 << 10) | 1
        );
        assert_eq!(sel("*").unwrap()[0].specificity, 0);
    }

    #[test]
    fn errors() {
        assert_eq!(
            sel("p::before"),
            Err(SelectorError::Unsupported("::before".into()))
        );
        assert_eq!(
            sel(":hover"),
            Err(SelectorError::Unsupported(":hover".into()))
        );
        assert_eq!(sel("p,"), Err(SelectorError::Invalid));
        assert_eq!(sel("> p"), Err(SelectorError::Invalid));
        assert_eq!(sel("p >"), Err(SelectorError::Invalid));
        assert_eq!(sel("#1a"), Err(SelectorError::Invalid));
        assert_eq!(
            sel(&vec!["a"; 40].join(" ")),
            Err(SelectorError::TooComplex)
        );
    }

    #[test]
    fn matching() {
        let doc = crate::parse(
            r#"<div id=a class="x y"><p lang="en-US">1</p><span data-k="Hello">2</span><p>3</p></div>"#,
        )
        .unwrap();
        let ps = doc.elements_by_name("p");
        let span = doc.elements_by_name("span")[0];
        let t = |s: &str, id| matches(&sel(s).unwrap()[0], doc.node(id));
        assert!(t("div p", ps[0]));
        assert!(t("#a > p", ps[1]));
        assert!(t(".x.y p:first-child", ps[0]));
        assert!(!t("p:first-child", ps[1]));
        assert!(t("p + span", span));
        assert!(t("p ~ p", ps[1]));
        assert!(!t("span + p + p", ps[1]));
        assert!(t("span + p", ps[1]));
        assert!(t("[lang|=en]", ps[0]));
        assert!(t("[data-k^=Hel]", span));
        assert!(!t("[data-k^=hel]", span));
        assert!(t("[data-k^=hel i]", span));
        assert!(t("[data-k$=llo]", span));
        assert!(t("[data-k*=ell]", span));
        assert!(t("DIV > SPAN", span));
        assert!(!t(".X p", ps[0]));
        assert!(!t(":root div", span));
        assert!(t(":root p", ps[0]));
    }
}
