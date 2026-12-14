//! Backtracking regular expressions over UTF-16 code units, following the
//! ECMAScript pattern grammar without the u-flag property escapes. Patterns
//! compile to a small instruction list. Matching keeps an explicit
//! backtrack stack, so nesting never recurses on the native stack except
//! through lookaround, which the syntax depth guard bounds. Every match
//! attempt has a step budget so a catastrophic pattern ends the task.
use std::rc::Rc;

/// Capture spans by group index; None for a group that did not take part.
pub type Captures = Vec<Option<(usize, usize)>>;

/// Instructions per compiled pattern.
const PROGRAM_LIMIT: usize = 4096;
/// Backtracking steps per search (all start positions together).
pub const STEP_LIMIT: usize = 400_000;
const DEPTH_LIMIT: usize = 24;

#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub global: bool,
    pub ignore_case: bool,
    pub multiline: bool,
    pub dot_all: bool,
    pub sticky: bool,
    pub unicode: bool,
    pub has_indices: bool,
}
impl Flags {
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut f = Flags::default();
        for c in s.chars() {
            let slot = match c {
                'g' => &mut f.global,
                'i' => &mut f.ignore_case,
                'm' => &mut f.multiline,
                's' => &mut f.dot_all,
                'y' => &mut f.sticky,
                'u' => &mut f.unicode,
                'd' => &mut f.has_indices,
                _ => return Err(format!("Invalid regular expression flags '{s}'")),
            };
            if std::mem::replace(slot, true) {
                return Err(format!("Invalid regular expression flags '{s}'"));
            }
        }
        Ok(f)
    }
    /// Canonical flag text in the order of RegExp.prototype.flags.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for (on, c) in [
            (self.has_indices, 'd'),
            (self.global, 'g'),
            (self.ignore_case, 'i'),
            (self.multiline, 'm'),
            (self.dot_all, 's'),
            (self.unicode, 'u'),
            (self.sticky, 'y'),
        ] {
            if on {
                s.push(c)
            }
        }
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Set {
    Digit,
    Word,
    Space,
}
#[derive(Clone, Debug)]
struct Class {
    negated: bool,
    ranges: Vec<(u32, u32)>,
    sets: Vec<(Set, bool)>,
}
#[derive(Clone, Copy, Debug)]
enum Assert {
    Start,
    End,
    Boundary(bool),
}
#[derive(Clone, Debug)]
enum Op {
    Char(u16),
    Any,
    Class(usize),
    Assert(Assert),
    /// Try the first target, backtrack to the second.
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    /// Reset a group's captures at the start of a loop iteration.
    Clear(usize),
    BackRef(usize),
    /// Record the position in a loop register.
    Mark(usize),
    /// Fail when an iteration consumed nothing.
    Progress(usize),
    /// Lookaround: negated, behind, end of its body.
    Look(bool, bool, usize),
    Done,
}

/// A compiled pattern.
pub struct Regex {
    pub source: Rc<str>,
    pub flags: Flags,
    prog: Vec<Op>,
    classes: Vec<Class>,
    /// Capture groups including group 0.
    pub groups: usize,
    /// Group names by index.
    pub names: Vec<(Rc<str>, usize)>,
    marks: usize,
}

#[derive(Debug)]
enum Node {
    Char(u16),
    Any,
    Class(Class),
    Assert(Assert),
    Group(Box<Node>, Option<usize>),
    Look(Box<Node>, bool, bool),
    BackRef(usize),
    NamedRef(Rc<str>),
    Alt(Vec<Node>),
    Concat(Vec<Node>),
    Repeat(Box<Node>, u32, Option<u32>, bool),
}

struct Parser<'a> {
    src: &'a [char],
    i: usize,
    groups: usize,
    names: Vec<(Rc<str>, usize)>,
    unicode: bool,
}

fn syntax(msg: &str) -> String {
    format!("Invalid regular expression: {msg}")
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.src.get(self.i).copied()
    }
    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn alt(&mut self, d: usize) -> Result<Node, String> {
        if d > DEPTH_LIMIT {
            return Err(syntax("nesting limit"));
        }
        let mut alts = vec![self.concat(d)?];
        while self.eat('|') {
            alts.push(self.concat(d)?);
        }
        Ok(if alts.len() == 1 {
            alts.pop().unwrap()
        } else {
            Node::Alt(alts)
        })
    }
    fn concat(&mut self, d: usize) -> Result<Node, String> {
        let mut items = vec![];
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom(d)?;
            let atom = self.quantifier(atom)?;
            items.push(atom);
        }
        Ok(Node::Concat(items))
    }
    fn number(&mut self) -> Option<u32> {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        if start == self.i {
            return None;
        }
        let s: String = self.src[start..self.i].iter().collect();
        Some(s.parse::<u32>().unwrap_or(u32::MAX))
    }
    fn quantifier(&mut self, atom: Node) -> Result<Node, String> {
        let start = self.i;
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                self.i += 1;
                let Some(min) = self.number() else {
                    self.i = start;
                    return Ok(atom);
                };
                let max = if self.eat(',') {
                    self.number()
                } else {
                    Some(min)
                };
                if !self.eat('}') {
                    // Annex B: an unmatched brace is a literal.
                    self.i = start;
                    return Ok(atom);
                }
                if max.is_some_and(|m| m < min) {
                    return Err(syntax("numbers out of order in {} quantifier"));
                }
                self.i -= 1;
                (min, max)
            }
            _ => return Ok(atom),
        };
        self.i += 1;
        if matches!(atom, Node::Assert(_)) || matches!(atom, Node::Look(_, _, true)) {
            return Err(syntax("Nothing to repeat"));
        }
        let greedy = !self.eat('?');
        Ok(Node::Repeat(Box::new(atom), min, max, greedy))
    }
    fn atom(&mut self, d: usize) -> Result<Node, String> {
        let c = self.peek().unwrap();
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Assert(Assert::Start),
            '$' => Node::Assert(Assert::End),
            '*' | '+' | '?' => return Err(syntax("Nothing to repeat")),
            '{' if self.unicode => return Err(syntax("Lone quantifier brackets")),
            '(' => {
                if self.eat('?') {
                    if self.eat(':') {
                        let inner = self.alt(d + 1)?;
                        self.close()?;
                        Node::Group(Box::new(inner), None)
                    } else if self.eat('=') || self.eat('!') {
                        let neg = self.src[self.i - 1] == '!';
                        let inner = self.alt(d + 1)?;
                        self.close()?;
                        Node::Look(Box::new(inner), neg, false)
                    } else if self.eat('<') {
                        if self.eat('=') || self.eat('!') {
                            let neg = self.src[self.i - 1] == '!';
                            let inner = self.alt(d + 1)?;
                            self.close()?;
                            Node::Look(Box::new(inner), neg, true)
                        } else {
                            let name = self.group_name()?;
                            if self.names.iter().any(|(n, _)| *n == name) {
                                return Err(syntax("Duplicate capture group name"));
                            }
                            self.groups += 1;
                            let idx = self.groups;
                            self.names.push((name, idx));
                            let inner = self.alt(d + 1)?;
                            self.close()?;
                            Node::Group(Box::new(inner), Some(idx))
                        }
                    } else {
                        return Err(syntax("Invalid group"));
                    }
                } else {
                    self.groups += 1;
                    let idx = self.groups;
                    let inner = self.alt(d + 1)?;
                    self.close()?;
                    Node::Group(Box::new(inner), Some(idx))
                }
            }
            ')' => return Err(syntax("Unmatched ')'")),
            '[' => Node::Class(self.class()?),
            '\\' => self.escape(false)?.into_node(),
            c => return Ok(chars(c)),
        })
    }
    fn close(&mut self) -> Result<(), String> {
        if self.eat(')') {
            Ok(())
        } else {
            Err(syntax("Unterminated group"))
        }
    }
    fn group_name(&mut self) -> Result<Rc<str>, String> {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            self.i += 1;
        }
        let name: String = self.src[start..self.i].iter().collect();
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || !self.eat('>') {
            return Err(syntax("Invalid capture group name"));
        }
        Ok(name.into())
    }
    fn hex(&mut self, n: usize) -> Option<u32> {
        let s: String = self.src.get(self.i..self.i + n)?.iter().collect();
        let v = u32::from_str_radix(&s, 16).ok()?;
        self.i += n;
        Some(v)
    }
    fn escape(&mut self, in_class: bool) -> Result<Esc, String> {
        let Some(c) = self.peek() else {
            return Err(syntax("\\ at end of pattern"));
        };
        self.i += 1;
        Ok(match c {
            'd' => Esc::Set(Set::Digit, false),
            'D' => Esc::Set(Set::Digit, true),
            'w' => Esc::Set(Set::Word, false),
            'W' => Esc::Set(Set::Word, true),
            's' => Esc::Set(Set::Space, false),
            'S' => Esc::Set(Set::Space, true),
            'b' if in_class => Esc::Unit(8),
            'b' => Esc::Assert(Assert::Boundary(false)),
            'B' if !in_class => Esc::Assert(Assert::Boundary(true)),
            'n' => Esc::Unit(10),
            'r' => Esc::Unit(13),
            't' => Esc::Unit(9),
            'v' => Esc::Unit(11),
            'f' => Esc::Unit(12),
            '0' if !self.peek().is_some_and(|c| c.is_ascii_digit()) => Esc::Unit(0),
            'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() => {
                    self.i += 1;
                    Esc::Unit(l as u32 % 32)
                }
                _ => {
                    self.i -= 1;
                    Esc::Unit('\\' as u32)
                }
            },
            'x' => match self.hex(2) {
                Some(v) => Esc::Unit(v),
                None => Esc::Unit('x' as u32),
            },
            'u' => {
                if self.peek() == Some('{') && self.unicode {
                    self.i += 1;
                    let start = self.i;
                    while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                        self.i += 1;
                    }
                    let s: String = self.src[start..self.i].iter().collect();
                    let v = u32::from_str_radix(&s, 16).ok().filter(|v| *v <= 0x10FFFF);
                    match (v, self.eat('}')) {
                        (Some(v), true) => Esc::Unit(v),
                        _ => return Err(syntax("Invalid Unicode escape")),
                    }
                } else {
                    match self.hex(4) {
                        Some(v) => Esc::Unit(v),
                        None => Esc::Unit('u' as u32),
                    }
                }
            }
            'k' if !in_class && self.peek() == Some('<') => {
                self.i += 1;
                Esc::Named(self.group_name()?)
            }
            '1'..='9' if !in_class => {
                self.i -= 1;
                let n = self.number().unwrap();
                Esc::Back(n as usize)
            }
            '1'..='7' => Esc::Unit(c as u32 - '0' as u32),
            c => Esc::Unit(c as u32),
        })
    }
    fn class(&mut self) -> Result<Class, String> {
        let negated = self.eat('^');
        let mut class = Class {
            negated,
            ranges: vec![],
            sets: vec![],
        };
        loop {
            let Some(c) = self.peek() else {
                return Err(syntax("Unterminated character class"));
            };
            self.i += 1;
            if c == ']' {
                return Ok(class);
            }
            let lo = match c {
                '\\' => match self.escape(true)? {
                    Esc::Unit(u) => u,
                    Esc::Set(s, n) => {
                        class.sets.push((s, n));
                        continue;
                    }
                    _ => return Err(syntax("Invalid class escape")),
                },
                c => c as u32,
            };
            if self.peek() == Some('-') && self.src.get(self.i + 1).is_some_and(|c| *c != ']') {
                self.i += 1;
                let c = self.peek().unwrap();
                self.i += 1;
                let hi = match c {
                    '\\' => match self.escape(true)? {
                        Esc::Unit(u) => u,
                        Esc::Set(s, n) => {
                            // Annex B: [a-\d] is a, -, and the set.
                            class.ranges.push((lo, lo));
                            class.ranges.push(('-' as u32, '-' as u32));
                            class.sets.push((s, n));
                            continue;
                        }
                        _ => return Err(syntax("Invalid class escape")),
                    },
                    c => c as u32,
                };
                if hi < lo {
                    return Err(syntax("Range out of order in character class"));
                }
                class.ranges.push((lo, hi));
            } else {
                class.ranges.push((lo, lo));
            }
        }
    }
}

enum Esc {
    Unit(u32),
    Set(Set, bool),
    Assert(Assert),
    Back(usize),
    Named(Rc<str>),
}
impl Esc {
    fn into_node(self) -> Node {
        match self {
            Esc::Unit(u) => match char::from_u32(u) {
                Some(c) if u > 0xFFFF => chars(c),
                _ => Node::Char(u as u16),
            },
            Esc::Set(s, n) => Node::Class(Class {
                negated: false,
                ranges: vec![],
                sets: vec![(s, n)],
            }),
            Esc::Assert(a) => Node::Assert(a),
            Esc::Back(n) => Node::BackRef(n),
            Esc::Named(n) => Node::NamedRef(n),
        }
    }
}
fn chars(c: char) -> Node {
    let mut buf = [0u16; 2];
    let units = c.encode_utf16(&mut buf);
    if units.len() == 1 {
        Node::Char(units[0])
    } else {
        Node::Concat(units.iter().map(|u| Node::Char(*u)).collect())
    }
}

struct Compiler {
    prog: Vec<Op>,
    classes: Vec<Class>,
    marks: usize,
    names: Vec<(Rc<str>, usize)>,
    groups: usize,
}
impl Compiler {
    fn emit(&mut self, op: Op) -> Result<usize, String> {
        if self.prog.len() >= PROGRAM_LIMIT {
            return Err(syntax("pattern size limit"));
        }
        self.prog.push(op);
        Ok(self.prog.len() - 1)
    }
    fn node(&mut self, n: &Node) -> Result<(), String> {
        match n {
            Node::Char(c) => {
                self.emit(Op::Char(*c))?;
            }
            Node::Any => {
                self.emit(Op::Any)?;
            }
            Node::Class(c) => {
                self.classes.push(c.clone());
                self.emit(Op::Class(self.classes.len() - 1))?;
            }
            Node::Assert(a) => {
                self.emit(Op::Assert(*a))?;
            }
            Node::Group(inner, idx) => {
                if let Some(i) = idx {
                    self.emit(Op::Save(2 * i))?;
                }
                self.node(inner)?;
                if let Some(i) = idx {
                    self.emit(Op::Save(2 * i + 1))?;
                }
            }
            Node::Look(inner, neg, behind) => {
                let at = self.emit(Op::Look(*neg, *behind, 0))?;
                self.node(inner)?;
                let end = self.emit(Op::Done)?;
                self.prog[at] = Op::Look(*neg, *behind, end);
            }
            Node::BackRef(n) => {
                if *n > self.groups {
                    // Annex B: an out-of-range reference is an octal escape.
                    let v = u32::from_str_radix(&n.to_string(), 8).unwrap_or(0);
                    self.emit(Op::Char(v as u16))?;
                } else {
                    self.emit(Op::BackRef(*n))?;
                }
            }
            Node::NamedRef(name) => {
                let i = self
                    .names
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, i)| *i)
                    .ok_or_else(|| syntax("Invalid named capture referenced"))?;
                self.emit(Op::BackRef(i))?;
            }
            Node::Alt(alts) => {
                let mut jumps = vec![];
                for (k, a) in alts.iter().enumerate() {
                    if k + 1 < alts.len() {
                        let split = self.emit(Op::Split(0, 0))?;
                        self.node(a)?;
                        jumps.push(self.emit(Op::Jmp(0))?);
                        let next = self.prog.len();
                        self.prog[split] = Op::Split(split + 1, next);
                    } else {
                        self.node(a)?;
                    }
                }
                let end = self.prog.len();
                for j in jumps {
                    self.prog[j] = Op::Jmp(end);
                }
            }
            Node::Concat(items) => {
                for i in items {
                    self.node(i)?;
                }
            }
            Node::Repeat(inner, min, max, greedy) => {
                let min = *min as usize;
                if min > 1000 || max.is_some_and(|m| m > 1000) {
                    return Err(syntax("quantifier size limit"));
                }
                // Captures inside a repeated group reset on each iteration.
                let mut inside = vec![];
                groups_in(inner, &mut inside);
                let body = |c: &mut Self| -> Result<(), String> {
                    for g in &inside {
                        c.emit(Op::Clear(*g))?;
                    }
                    c.node(inner)
                };
                for _ in 0..min {
                    body(self)?;
                }
                match max {
                    None => {
                        let mark = self.marks;
                        self.marks += 1;
                        let split = self.emit(Op::Split(0, 0))?;
                        self.emit(Op::Mark(mark))?;
                        body(self)?;
                        self.emit(Op::Progress(mark))?;
                        self.emit(Op::Jmp(split))?;
                        let end = self.prog.len();
                        self.prog[split] = if *greedy {
                            Op::Split(split + 1, end)
                        } else {
                            Op::Split(end, split + 1)
                        };
                    }
                    Some(max) => {
                        let extra = *max as usize - min;
                        let mut splits = vec![];
                        for _ in 0..extra {
                            splits.push(self.emit(Op::Split(0, 0))?);
                            body(self)?;
                        }
                        let end = self.prog.len();
                        for s in splits {
                            self.prog[s] = if *greedy {
                                Op::Split(s + 1, end)
                            } else {
                                Op::Split(end, s + 1)
                            };
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Regex {
    pub fn new(source: &str, flags: &str) -> Result<Regex, String> {
        let flags = Flags::parse(flags)?;
        if source.len() > 4096 {
            return Err(syntax("pattern size limit"));
        }
        let src: Vec<char> = source.chars().collect();
        let mut p = Parser {
            src: &src,
            i: 0,
            groups: 0,
            names: vec![],
            unicode: flags.unicode,
        };
        let tree = p.alt(0)?;
        if p.i < src.len() {
            return Err(syntax("Unmatched ')'"));
        }
        let mut c = Compiler {
            prog: vec![],
            classes: vec![],
            marks: 0,
            names: p.names.clone(),
            groups: p.groups,
        };
        c.emit(Op::Save(0))?;
        c.node(&tree)?;
        c.emit(Op::Save(1))?;
        c.emit(Op::Done)?;
        Ok(Regex {
            source: if source.is_empty() {
                "(?:)".into()
            } else {
                source.into()
            },
            flags,
            prog: c.prog,
            classes: c.classes,
            groups: p.groups + 1,
            names: p.names,
            marks: c.marks,
        })
    }

    /// Search from `start`. Returns capture spans indexed by group, and the
    /// number of steps spent. Sticky searches only try `start`.
    pub fn exec(
        &self,
        text: &[u16],
        start: usize,
        steps: &mut usize,
    ) -> Result<Option<Captures>, String> {
        if start > text.len() {
            return Ok(None);
        }
        let last = if self.flags.sticky { start } else { text.len() };
        for at in start..=last {
            let mut slots = vec![usize::MAX; self.groups * 2 + self.marks];
            if self.run(text, 0, at, &mut slots, steps)?.is_some() {
                let caps = (0..self.groups)
                    .map(|g| {
                        let (a, b) = (slots[2 * g], slots[2 * g + 1]);
                        (a != usize::MAX && b != usize::MAX).then_some((a, b))
                    })
                    .collect();
                return Ok(Some(caps));
            }
        }
        Ok(None)
    }

    fn fold(&self, u: u16) -> u32 {
        if !self.flags.ignore_case {
            return u.into();
        }
        canon(u)
    }

    fn class_has(&self, c: &Class, u: u16) -> bool {
        let test = |v: u32| {
            c.ranges.iter().any(|(a, b)| (*a..=*b).contains(&v))
                || c.sets.iter().any(|(s, neg)| set_has(*s, v) != *neg)
        };
        let mut hit = test(u.into());
        if !hit && self.flags.ignore_case {
            let up = canon(u);
            hit = test(up) || lower(u).is_some_and(test);
        }
        hit != c.negated
    }

    /// Code units of the character at `pos`: a surrogate pair counts as
    /// one character with the u flag.
    fn width(&self, text: &[u16], pos: usize) -> usize {
        if self.flags.unicode
            && text.get(pos).is_some_and(|u| (0xD800..0xDC00).contains(u))
            && text
                .get(pos + 1)
                .is_some_and(|u| (0xDC00..0xE000).contains(u))
        {
            2
        } else {
            1
        }
    }
    fn word_at(&self, text: &[u16], i: usize) -> bool {
        text.get(i).is_some_and(|u| set_has(Set::Word, (*u).into()))
    }

    /// Run from `pc` at `pos`. Returns the end position on success; the
    /// slots hold the captures of the successful path.
    fn run(
        &self,
        text: &[u16],
        pc: usize,
        pos: usize,
        slots: &mut [usize],
        steps: &mut usize,
    ) -> Result<Option<usize>, String> {
        enum Back {
            Try(usize, usize),
            Restore(usize, usize),
        }
        let mut stack: Vec<Back> = vec![];
        let (mut pc, mut pos) = (pc, pos);
        let caps = self.groups * 2;
        loop {
            *steps += 1;
            if *steps > STEP_LIMIT {
                return Err("Regular expression step limit".into());
            }
            if stack.len() > 100_000 {
                return Err("Regular expression backtrack limit".into());
            }
            let ok = match &self.prog[pc] {
                Op::Char(c) => {
                    let hit = text
                        .get(pos)
                        .is_some_and(|u| self.fold(*u) == self.fold(*c));
                    if hit {
                        pos += 1;
                        pc += 1;
                    }
                    hit
                }
                Op::Any => {
                    let hit = text.get(pos).is_some_and(|u| {
                        self.flags.dot_all || !matches!(u, 10 | 13 | 0x2028 | 0x2029)
                    });
                    if hit {
                        pos += self.width(text, pos);
                        pc += 1;
                    }
                    hit
                }
                Op::Class(i) => {
                    let w = self.width(text, pos);
                    let hit = if w == 2 {
                        let cp = 0x10000
                            + ((u32::from(text[pos]) - 0xD800) << 10)
                            + (u32::from(text[pos + 1]) - 0xDC00);
                        let c = &self.classes[*i];
                        c.ranges.iter().any(|(a, b)| (*a..=*b).contains(&cp))
                            || c.sets.iter().any(|(_, neg)| *neg)
                    } else {
                        text.get(pos)
                            .is_some_and(|u| self.class_has(&self.classes[*i], *u))
                    };
                    let hit = if w == 2 {
                        hit != self.classes[*i].negated
                    } else {
                        hit
                    };
                    if hit {
                        pos += w.max(1);
                        pc += 1;
                    }
                    hit
                }
                Op::Assert(a) => {
                    let line = |u: u16| matches!(u, 10 | 13 | 0x2028 | 0x2029);
                    let hit = match a {
                        Assert::Start => pos == 0 || self.flags.multiline && line(text[pos - 1]),
                        Assert::End => pos == text.len() || self.flags.multiline && line(text[pos]),
                        Assert::Boundary(neg) => {
                            let before = pos > 0 && self.word_at(text, pos - 1);
                            (before != self.word_at(text, pos)) != *neg
                        }
                    };
                    pc += 1;
                    hit
                }
                Op::Split(a, b) => {
                    stack.push(Back::Try(*b, pos));
                    pc = *a;
                    true
                }
                Op::Jmp(t) => {
                    pc = *t;
                    true
                }
                Op::Save(s) => {
                    stack.push(Back::Restore(*s, slots[*s]));
                    slots[*s] = pos;
                    pc += 1;
                    true
                }
                Op::Clear(g) => {
                    for s in [2 * g, 2 * g + 1] {
                        stack.push(Back::Restore(s, slots[s]));
                        slots[s] = usize::MAX;
                    }
                    pc += 1;
                    true
                }
                Op::Mark(m) => {
                    let s = caps + m;
                    stack.push(Back::Restore(s, slots[s]));
                    slots[s] = pos;
                    pc += 1;
                    true
                }
                Op::Progress(m) => {
                    pc += 1;
                    slots[caps + m] != pos
                }
                Op::BackRef(n) => {
                    let (a, b) = (slots[2 * n], slots[2 * n + 1]);
                    if a == usize::MAX || b == usize::MAX || b < a {
                        pc += 1;
                        true
                    } else {
                        let len = b - a;
                        let hit = pos + len <= text.len()
                            && (0..len).all(|k| self.fold(text[a + k]) == self.fold(text[pos + k]));
                        if hit {
                            pos += len;
                            pc += 1;
                        }
                        hit
                    }
                }
                Op::Look(neg, behind, end) => {
                    let mut inner = slots.to_vec();
                    let found = if *behind {
                        let mut found = false;
                        for from in (0..=pos).rev() {
                            let mut trial = slots.to_vec();
                            if self.run(text, pc + 1, from, &mut trial, steps)? == Some(pos) {
                                inner = trial;
                                found = true;
                                break;
                            }
                        }
                        found
                    } else {
                        self.run(text, pc + 1, pos, &mut inner, steps)?.is_some()
                    };
                    if found != *neg {
                        if !*neg {
                            for (s, v) in inner.iter().enumerate().take(caps) {
                                if slots[s] != *v {
                                    stack.push(Back::Restore(s, slots[s]));
                                    slots[s] = *v;
                                }
                            }
                        }
                        pc = end + 1;
                        true
                    } else {
                        false
                    }
                }
                Op::Done => return Ok(Some(pos)),
            };
            if ok {
                continue;
            }
            loop {
                match stack.pop() {
                    None => return Ok(None),
                    Some(Back::Restore(s, v)) => slots[s] = v,
                    Some(Back::Try(p, at)) => {
                        pc = p;
                        pos = at;
                        break;
                    }
                }
            }
        }
    }
}

fn groups_in(n: &Node, out: &mut Vec<usize>) {
    match n {
        Node::Group(inner, idx) => {
            if let Some(i) = idx {
                out.push(*i)
            }
            groups_in(inner, out)
        }
        Node::Look(inner, ..) | Node::Repeat(inner, ..) => groups_in(inner, out),
        Node::Alt(v) | Node::Concat(v) => v.iter().for_each(|x| groups_in(x, out)),
        _ => {}
    }
}
fn set_has(s: Set, v: u32) -> bool {
    match s {
        Set::Digit => (48..=57).contains(&v),
        Set::Word => {
            (48..=57).contains(&v) || (65..=90).contains(&v) || (97..=122).contains(&v) || v == 95
        }
        Set::Space => matches!(
            v,
            9..=13 | 32 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
        ),
    }
}
/// Canonicalize for case-insensitive matching without the u flag.
fn canon(u: u16) -> u32 {
    let Some(c) = char::from_u32(u.into()) else {
        return u.into();
    };
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(x), None) if (x as u32) <= 0xFFFF && !(u >= 128 && (x as u32) < 128) => x as u32,
        _ => u.into(),
    }
}
fn lower(u: u16) -> Option<u32> {
    let c = char::from_u32(u.into())?;
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) if (x as u32) <= 0xFFFF => Some(x as u32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn find(p: &str, f: &str, s: &str) -> Option<Vec<Option<String>>> {
        let re = Regex::new(p, f).unwrap();
        let t: Vec<u16> = s.encode_utf16().collect();
        let mut steps = 0;
        re.exec(&t, 0, &mut steps).unwrap().map(|caps| {
            caps.into_iter()
                .map(|c| c.map(|(a, b)| String::from_utf16_lossy(&t[a..b])))
                .collect()
        })
    }
    fn whole(p: &str, f: &str, s: &str) -> Option<String> {
        find(p, f, s).map(|c| c[0].clone().unwrap())
    }
    #[test]
    fn basics() {
        assert_eq!(whole("b+", "", "abbbc").as_deref(), Some("bbb"));
        assert_eq!(whole("b+?", "", "abbbc").as_deref(), Some("b"));
        assert_eq!(whole("a.c", "", "xa\ncabc").as_deref(), Some("abc"));
        assert_eq!(whole("a.c", "s", "a\nc").as_deref(), Some("a\nc"));
        assert_eq!(whole("^b", "m", "a\nb").as_deref(), Some("b"));
        assert_eq!(whole("^b", "", "a\nb"), None);
        assert_eq!(whole("\\d{2,3}", "", "a12345").as_deref(), Some("123"));
        assert_eq!(whole("[^a-c]+", "", "abcdefa").as_deref(), Some("def"));
        assert_eq!(whole("HELLO", "i", "say hello").as_deref(), Some("hello"));
        assert_eq!(whole("[A-Z]+", "i", "abc1").as_deref(), Some("abc"));
        assert_eq!(whole("\\bcat\\b", "", "concat cat").as_deref(), Some("cat"));
        assert_eq!(whole("a{,2}", "", "a{,2}").as_deref(), Some("a{,2}"));
        assert_eq!(whole("(?:)", "", "x").as_deref(), Some(""));
    }
    #[test]
    fn groups_and_lookaround() {
        let c = find("(\\w+)@(\\w+)\\.com", "", "mail bob@site.com now").unwrap();
        assert_eq!(c[1].as_deref(), Some("bob"));
        assert_eq!(c[2].as_deref(), Some("site"));
        assert_eq!(whole("(a)\\1", "", "xaab").as_deref(), Some("aa"));
        assert_eq!(
            whole("(?<y>\\d{4})-\\k<y>", "", "2024-2024").as_deref(),
            Some("2024-2024")
        );
        assert_eq!(whole("\\d+(?=px)", "", "10em 20px").as_deref(), Some("20"));
        assert_eq!(
            whole("\\d+(?!px|\\d)", "", "20px 30em").as_deref(),
            Some("30")
        );
        assert_eq!(whole("(?<=\\$)\\d+", "", "cost $42").as_deref(), Some("42"));
        assert_eq!(
            whole("(?<!\\$)\\b\\d+", "", "$42 17").as_deref(),
            Some("17")
        );
        let c = find("(a)|(b)", "", "b").unwrap();
        assert_eq!(c[1], None);
        assert_eq!(c[2].as_deref(), Some("b"));
        let c = find("(a|b)*", "", "abab").unwrap();
        assert_eq!(c[1].as_deref(), Some("b"));
        let c = find("(?:(a)|b)+", "", "ab").unwrap();
        assert_eq!(c[1], None);
    }
    #[test]
    fn empty_loops_and_budget() {
        assert_eq!(whole("(a*)*b", "", "aaab").as_deref(), Some("aaab"));
        assert_eq!(whole("(?:a?)+$", "", "aa").as_deref(), Some("aa"));
        let re = Regex::new("(a+)+$", "").unwrap();
        let t: Vec<u16> = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaab"
            .encode_utf16()
            .collect();
        let mut steps = 0;
        assert!(re.exec(&t, 0, &mut steps).unwrap_err().contains("limit"));
    }
    #[test]
    fn errors() {
        for p in [
            "(",
            "a)",
            "*a",
            "[b-a]",
            "a{3,1}",
            "(?<1x>a)",
            "\\k<nope>(?<a>x)",
        ] {
            assert!(Regex::new(p, "").is_err(), "{p}");
        }
        assert!(Regex::new("a", "gg").is_err());
        assert!(Regex::new("a", "z").is_err());
        assert_eq!(Flags::parse("ygi").unwrap().text(), "giy");
    }
}
