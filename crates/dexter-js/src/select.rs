//! CSS selectors for querySelector, querySelectorAll, matches and closest.
//! Supports type, universal, #id, .class and attribute selectors
//! ([a], [a=v], [a~=v], [a|=v], [a^=v], [a$=v], [a*=v], optional i flag),
//! the descendant and child combinators, and selector lists. Only elements
//! the host registered are visible, so combinators walk registered
//! ancestors. A child combinator needs a registered direct parent.

#[derive(Debug, Clone, Copy, PartialEq)]
enum AttrOp {
    Exists,
    Equals,
    Word,
    Dash,
    Prefix,
    Suffix,
    Contains,
}
#[derive(Debug, Default)]
pub struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<(String, AttrOp, String, bool)>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Combinator {
    Descendant,
    Child,
}
/// One complex selector, rightmost compound first.
#[derive(Debug)]
pub struct Complex(Vec<(Compound, Combinator)>);
pub type List = Vec<Complex>;

/// What a matcher needs to know about one element.
pub trait Node {
    fn tag(&self) -> &str;
    fn attr(&self, name: &str) -> Option<&str>;
    /// The nearest registered ancestor and whether it is the DOM parent.
    fn up(&self) -> Option<(Self, bool)>
    where
        Self: Sized;
}

fn ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

struct P<'a> {
    s: &'a [char],
    i: usize,
}
impl P<'_> {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }
    fn ws(&mut self) -> bool {
        let start = self.i;
        while self.peek().is_some_and(char::is_whitespace) {
            self.i += 1
        }
        self.i > start
    }
    fn ident(&mut self) -> Result<String, String> {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == '\\' {
                self.i += 1;
                let e = self.peek().ok_or("Bad escape")?;
                out.push(e);
                self.i += 1;
            } else if ident_char(c) {
                out.push(c);
                self.i += 1;
            } else {
                break;
            }
        }
        if out.is_empty() || out.starts_with(|c: char| c.is_ascii_digit()) {
            return Err("Expected identifier".into());
        }
        Ok(out)
    }
    fn value(&mut self) -> Result<String, String> {
        match self.peek() {
            Some(q @ ('"' | '\'')) => {
                self.i += 1;
                let mut out = String::new();
                loop {
                    let c = self.peek().ok_or("Unclosed string")?;
                    self.i += 1;
                    if c == q {
                        return Ok(out);
                    }
                    if c == '\\' {
                        let e = self.peek().ok_or("Bad escape")?;
                        self.i += 1;
                        out.push(e);
                    } else {
                        out.push(c);
                    }
                }
            }
            _ => self.ident(),
        }
    }
    fn compound(&mut self) -> Result<Compound, String> {
        let mut c = Compound::default();
        let start = self.i;
        if self.peek() == Some('*') {
            self.i += 1;
        } else if self.peek().is_some_and(ident_char) {
            c.tag = Some(self.ident()?.to_ascii_lowercase());
        }
        loop {
            match self.peek() {
                Some('#') => {
                    self.i += 1;
                    let id = self.ident()?;
                    c.id = Some(id);
                }
                Some('.') => {
                    self.i += 1;
                    c.classes.push(self.ident()?);
                }
                Some('[') => {
                    self.i += 1;
                    self.ws();
                    let name = self.ident()?.to_ascii_lowercase();
                    self.ws();
                    let op = match self.peek() {
                        Some(']') => AttrOp::Exists,
                        Some('=') => AttrOp::Equals,
                        Some('~') => AttrOp::Word,
                        Some('|') => AttrOp::Dash,
                        Some('^') => AttrOp::Prefix,
                        Some('$') => AttrOp::Suffix,
                        Some('*') => AttrOp::Contains,
                        _ => return Err("Bad attribute selector".into()),
                    };
                    let mut value = String::new();
                    let mut fold = false;
                    if op != AttrOp::Exists {
                        self.i += if op == AttrOp::Equals { 1 } else { 2 };
                        if op != AttrOp::Equals && self.s.get(self.i - 1) != Some(&'=') {
                            return Err("Bad attribute selector".into());
                        }
                        self.ws();
                        value = self.value()?;
                        self.ws();
                        if matches!(self.peek(), Some('i' | 'I')) {
                            self.i += 1;
                            fold = true;
                            self.ws();
                        } else if matches!(self.peek(), Some('s' | 'S')) {
                            self.i += 1;
                            self.ws();
                        }
                    }
                    if self.peek() != Some(']') {
                        return Err("Bad attribute selector".into());
                    }
                    self.i += 1;
                    c.attrs.push((name, op, value, fold));
                }
                Some(':') => return Err("Pseudo-classes are not supported".into()),
                _ => break,
            }
        }
        if self.i == start {
            return Err("Expected selector".into());
        }
        Ok(c)
    }
}

/// Parse a selector list. Errors name the problem for a SyntaxError.
pub fn parse(src: &str) -> Result<List, String> {
    if src.len() > 1024 {
        return Err("Selector too long".into());
    }
    let s: Vec<char> = src.chars().collect();
    let mut p = P { s: &s, i: 0 };
    let mut list = vec![];
    loop {
        p.ws();
        let mut parts: Vec<(Compound, Combinator)> = vec![];
        let mut comb = Combinator::Descendant;
        loop {
            parts.push((p.compound()?, comb));
            if parts.len() > 16 {
                return Err("Selector too complex".into());
            }
            let spaced = p.ws();
            match p.peek() {
                Some('>') => {
                    p.i += 1;
                    p.ws();
                    comb = Combinator::Child;
                }
                Some('+' | '~') => return Err("Sibling combinators are not supported".into()),
                Some(',') | None => break,
                _ if spaced => comb = Combinator::Descendant,
                _ => return Err("Unexpected character in selector".into()),
            }
        }
        // Each entry's combinator links it to the compound on its left.
        let mut rev = vec![];
        for k in (0..parts.len()).rev() {
            let link = parts[k].1;
            rev.push((std::mem::take(&mut parts[k].0), link));
        }
        // rev[j].1 is the combinator between rev[j] and rev[j + 1].
        list.push(Complex(rev));
        if list.len() > 16 {
            return Err("Selector list too long".into());
        }
        if p.peek() == Some(',') {
            p.i += 1;
            continue;
        }
        break;
    }
    Ok(list)
}

fn compound_matches<N: Node>(c: &Compound, n: &N) -> bool {
    if c.tag.as_deref().is_some_and(|t| t != n.tag()) {
        return false;
    }
    if let Some(id) = &c.id
        && n.attr("id") != Some(id.as_str())
    {
        return false;
    }
    if !c.classes.is_empty() {
        let class = n.attr("class").unwrap_or("");
        if !c
            .classes
            .iter()
            .all(|k| class.split_ascii_whitespace().any(|w| w == k))
        {
            return false;
        }
    }
    c.attrs.iter().all(|(name, op, want, fold)| {
        let Some(have) = n.attr(name) else {
            return false;
        };
        let (have, want) = if *fold {
            (have.to_lowercase(), want.to_lowercase())
        } else {
            (have.to_owned(), want.clone())
        };
        match op {
            AttrOp::Exists => true,
            AttrOp::Equals => have == want,
            AttrOp::Word => have.split_ascii_whitespace().any(|w| w == want),
            AttrOp::Dash => have == want || have.starts_with(&format!("{want}-")),
            AttrOp::Prefix => !want.is_empty() && have.starts_with(&want),
            AttrOp::Suffix => !want.is_empty() && have.ends_with(&want),
            AttrOp::Contains => !want.is_empty() && have.contains(&want),
        }
    })
}

fn complex_from<N: Node>(parts: &[(Compound, Combinator)], n: &N) -> bool {
    let Some(((first, link), rest)) = parts.split_first() else {
        return true;
    };
    if !compound_matches(first, n) {
        return false;
    }
    if rest.is_empty() {
        return true;
    }
    match link {
        Combinator::Child => match n.up() {
            Some((p, true)) => complex_from(rest, &p),
            _ => false,
        },
        Combinator::Descendant => {
            let mut cur = n.up();
            while let Some((p, _)) = cur {
                if complex_from(rest, &p) {
                    return true;
                }
                cur = p.up();
            }
            false
        }
    }
}

/// Whether the element matches any selector in the list.
pub fn matches<N: Node>(list: &List, n: &N) -> bool {
    list.iter().any(|c| complex_from(&c.0, n))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Copy)]
    struct T(usize);
    // html > body.main > (div#box.card[data-k=v] > span.x) ; p
    type Entry = (
        &'static str,
        &'static [(&'static str, &'static str)],
        Option<(usize, bool)>,
    );
    const TREE: [Entry; 4] = [
        ("body", &[("class", "main")], None),
        (
            "div",
            &[("id", "box"), ("class", "card wide"), ("data-k", "Value")],
            Some((0, false)),
        ),
        ("span", &[("class", "x")], Some((1, true))),
        ("p", &[("lang", "en-US")], Some((0, true))),
    ];
    impl Node for T {
        fn tag(&self) -> &str {
            TREE[self.0].0
        }
        fn attr(&self, name: &str) -> Option<&str> {
            TREE[self.0]
                .1
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| *v)
        }
        fn up(&self) -> Option<(Self, bool)> {
            TREE[self.0].2.map(|(p, d)| (T(p), d))
        }
    }
    fn hits(sel: &str) -> Vec<usize> {
        let list = parse(sel).unwrap();
        (0..TREE.len()).filter(|i| matches(&list, &T(*i))).collect()
    }
    #[test]
    fn selectors() {
        assert_eq!(hits("div"), vec![1]);
        assert_eq!(hits("#box"), vec![1]);
        assert_eq!(hits(".card.wide"), vec![1]);
        assert_eq!(hits(".main span"), vec![2]);
        assert_eq!(hits("div > span"), vec![2]);
        assert_eq!(hits("body > div"), Vec::<usize>::new());
        assert_eq!(hits("body > p, #box"), vec![1, 3]);
        assert_eq!(hits("[data-k]"), vec![1]);
        assert_eq!(hits("[data-k=value i]"), vec![1]);
        assert_eq!(hits("[data-k='Value']"), vec![1]);
        assert_eq!(hits("[class~=wide]"), vec![1]);
        assert_eq!(hits("[lang|=en]"), vec![3]);
        assert_eq!(hits("[class^=ca][class$=de][class*='d w']"), vec![1]);
        assert_eq!(hits("*"), vec![0, 1, 2, 3]);
        assert_eq!(hits("body *  span.x"), vec![2]);
    }
    #[test]
    fn rejects() {
        for s in ["", "a:hover", "a + b", "a ~ b", "[x", "..a", "#1a", "a,"] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
}
