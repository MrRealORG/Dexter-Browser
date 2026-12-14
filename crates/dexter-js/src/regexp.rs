//! RegExp objects and the string methods that take a pattern. Matching runs
//! in regex.rs over UTF-16 code units, the same indices string methods use.
use super::regex::{Captures, Regex};
use super::*;

fn text16(u: &[u16]) -> Value {
    Str(String::from_utf16_lossy(u).into())
}

impl Runtime {
    pub(super) fn regexp(&mut self, re: Rc<Regex>) -> Result<Value> {
        Ok(Ref(self.alloc(Cell::RegExp { re, last: Num(0.) })?))
    }
    pub(super) fn as_regex(&self, v: &Value) -> Option<(usize, Rc<Regex>)> {
        match v {
            Ref(id) => match self.cell(*id) {
                Cell::RegExp { re, .. } => Some((*id, re.clone())),
                _ => None,
            },
            _ => None,
        }
    }
    /// RegExp(pattern, flags) and new RegExp(pattern, flags).
    pub(super) fn make_regexp(&mut self, args: &[Value]) -> Result<Value> {
        let flags = match args.get(1) {
            None | Some(Undefined) => None,
            Some(f) => Some(self.stringify(f)?),
        };
        let (source, flags) = match args.first() {
            Some(v) if self.as_regex(v).is_some() => {
                let (_, re) = self.as_regex(v).unwrap();
                if flags.is_none() {
                    return self.regexp(re);
                }
                (re.source.to_string(), flags.unwrap())
            }
            None | Some(Undefined) => ("(?:)".into(), flags.unwrap_or_default()),
            Some(v) => (self.stringify(v)?.to_string(), flags.unwrap_or_default()),
        };
        match Regex::new(&source, &flags) {
            Ok(re) => self.regexp(Rc::new(re)),
            Err(e) => self.throw("SyntaxError", &e),
        }
    }
    pub(super) fn regexp_property(&self, re: &Regex, last: &Value, key: &str) -> Option<Value> {
        let f = re.flags;
        Some(match key {
            "source" => Str(re.source.clone()),
            "flags" => Str(f.text().into()),
            "global" => Bool(f.global),
            "ignoreCase" => Bool(f.ignore_case),
            "multiline" => Bool(f.multiline),
            "dotAll" => Bool(f.dot_all),
            "sticky" => Bool(f.sticky),
            "unicode" => Bool(f.unicode),
            "hasIndices" => Bool(f.has_indices),
            "lastIndex" => last.clone(),
            "constructor" => Builtin("RegExp"),
            _ => return None,
        })
    }
    pub(super) fn regexp_text(re: &Regex) -> String {
        format!("/{}/{}", re.source, re.flags.text())
    }
    fn last_index(&mut self, id: usize) -> Result<usize> {
        let Cell::RegExp { last, .. } = self.cell(id) else {
            unreachable!()
        };
        let n = self.numeric(last.clone())?;
        Ok(if n.is_nan() || n <= 0. {
            0
        } else {
            n.min(1e9) as usize
        })
    }
    fn set_last(&mut self, id: usize, v: usize) {
        if let Cell::RegExp { last, .. } = self.write(id) {
            *last = Num(v as f64)
        }
    }
    /// One search with the pattern's own steps charged to the task.
    fn search(&mut self, re: &Regex, units: &[u16], from: usize) -> Result<Option<Captures>> {
        let mut steps = 0;
        let r = re.exec(units, from, &mut steps);
        self.spend(steps / 64 + 1)?;
        r
    }
    /// RegExpBuiltinExec: honours and updates lastIndex for g and y.
    fn exec_raw(&mut self, id: usize, re: &Regex, units: &[u16]) -> Result<Option<Captures>> {
        let tracks = re.flags.global || re.flags.sticky;
        let from = if tracks { self.last_index(id)? } else { 0 };
        if from > units.len() {
            self.set_last(id, 0);
            return Ok(None);
        }
        let r = self.search(re, units, from)?;
        if tracks {
            let next = r.as_ref().map_or(0, |c| c[0].unwrap().1);
            self.set_last(id, next);
        }
        Ok(r)
    }
    /// The array exec and match return, with index, input and groups.
    fn match_array(
        &mut self,
        re: &Regex,
        caps: &[Option<(usize, usize)>],
        units: &[u16],
        input: &Text,
    ) -> Result<Value> {
        let items = caps
            .iter()
            .map(|c| c.map_or(Undefined, |(a, b)| text16(&units[a..b])))
            .collect();
        let list = self.list(items)?;
        let Ref(lid) = list else { unreachable!() };
        let groups = if re.names.is_empty() {
            Undefined
        } else {
            let g = self.record(None)?;
            let Ref(gid) = g else { unreachable!() };
            self.assign(gid, "\0nullproto", Bool(true))?;
            for (name, i) in &re.names {
                let v = caps[*i].map_or(Undefined, |(a, b)| text16(&units[a..b]));
                self.assign(gid, name, v)?;
            }
            g
        };
        let index = caps[0].map_or(0, |c| c.0);
        self.assign(lid, "index", Num(index as f64))?;
        self.assign(lid, "input", Str(input.clone()))?;
        self.assign(lid, "groups", groups)?;
        Ok(list)
    }
    pub(super) fn regexp_method(
        &mut self,
        id: usize,
        key: &str,
        args: &[Value],
    ) -> Result<Option<Value>> {
        let Cell::RegExp { re, .. } = self.cell(id) else {
            unreachable!()
        };
        let re = re.clone();
        Ok(Some(match key {
            "test" | "exec" => {
                let s = self.stringify(args.first().unwrap_or(&Undefined))?;
                let units: Vec<u16> = s.encode_utf16().collect();
                let r = self.exec_raw(id, &re, &units)?;
                if key == "test" {
                    Bool(r.is_some())
                } else {
                    match r {
                        Some(caps) => self.match_array(&re, &caps, &units, &s)?,
                        None => Null,
                    }
                }
            }
            "toString" => Str(Self::regexp_text(&re).into()),
            _ => return Ok(None),
        }))
    }
    /// String.prototype methods given a RegExp argument.
    pub(super) fn string_regex(
        &mut self,
        s: &Text,
        key: &str,
        id: usize,
        re: Rc<Regex>,
        args: &[Value],
        d: usize,
    ) -> Result<Value> {
        let units: Vec<u16> = s.encode_utf16().collect();
        match key {
            "search" => {
                let r = self.search(&re, &units, 0)?;
                Ok(Num(r.map_or(-1., |c| c[0].unwrap().0 as f64)))
            }
            "match" if !re.flags.global => match self.exec_raw(id, &re, &units)? {
                Some(caps) => self.match_array(&re, &caps, &units, s),
                None => Ok(Null),
            },
            "match" | "matchAll" => {
                if key == "matchAll" && !re.flags.global {
                    return self.throw(
                        "TypeError",
                        "String.prototype.matchAll called with a non-global RegExp argument",
                    );
                }
                let mut out = vec![];
                let mut at = if key == "matchAll" {
                    self.last_index(id)?
                } else {
                    0
                };
                while at <= units.len() {
                    let Some(caps) = self.search(&re, &units, at)? else {
                        break;
                    };
                    let (a, b) = caps[0].unwrap();
                    out.push(if key == "match" {
                        text16(&units[a..b])
                    } else {
                        self.match_array(&re, &caps, &units, s)?
                    });
                    if out.len() > 512 {
                        return Err("Array size limit".into());
                    }
                    at = if b == a { b + 1 } else { b };
                    if re.flags.sticky && at != b {
                        break;
                    }
                }
                if key == "match" {
                    self.set_last(id, 0);
                    if out.is_empty() {
                        return Ok(Null);
                    }
                }
                self.list(out)
            }
            "replace" | "replaceAll" => {
                if key == "replaceAll" && !re.flags.global {
                    return self.throw(
                        "TypeError",
                        "replaceAll must be called with a global RegExp",
                    );
                }
                let with = args.get(1).cloned().unwrap_or(Undefined);
                let template = if with.is_callable() {
                    None
                } else {
                    Some(self.stringify(&with)?)
                };
                let mut found = vec![];
                if re.flags.global {
                    let mut at = 0;
                    while at <= units.len() {
                        let Some(caps) = self.search(&re, &units, at)? else {
                            break;
                        };
                        let (a, b) = caps[0].unwrap();
                        if re.flags.sticky && a != at {
                            break;
                        }
                        at = if b == a { b + 1 } else { b };
                        found.push(caps);
                        if found.len() > 4096 {
                            return Err("Replacement count limit".into());
                        }
                    }
                    self.set_last(id, 0);
                } else if let Some(caps) = self.exec_raw(id, &re, &units)? {
                    found.push(caps);
                }
                let mut out: Vec<u16> = vec![];
                let mut tail = 0;
                for caps in found {
                    let (a, b) = caps[0].unwrap();
                    out.extend_from_slice(&units[tail..a]);
                    let rep: Vec<u16> = match &template {
                        Some(t) => expand(t, &caps, &re.names, &units),
                        None => {
                            let mut call: Vec<Value> = caps
                                .iter()
                                .map(|c| c.map_or(Undefined, |(x, y)| text16(&units[x..y])))
                                .collect();
                            call.push(Num(a as f64));
                            call.push(Str(s.clone()));
                            if !re.names.is_empty() {
                                let g = self.record(None)?;
                                let Ref(gid) = g else { unreachable!() };
                                self.assign(gid, "\0nullproto", Bool(true))?;
                                for (name, i) in &re.names {
                                    let v =
                                        caps[*i].map_or(Undefined, |(x, y)| text16(&units[x..y]));
                                    self.assign(gid, name, v)?;
                                }
                                call.push(g);
                            }
                            let r = self.invoke(with.clone(), &call, d + 1)?;
                            self.stringify(&r)?.encode_utf16().collect()
                        }
                    };
                    out.extend(rep);
                    if out.len() > STRING_LIMIT {
                        return Err("String length limit".into());
                    }
                    tail = b;
                }
                out.extend_from_slice(&units[tail..]);
                Ok(text16(&out))
            }
            "split" => {
                let max = match args.get(1) {
                    None | Some(Undefined) => u32::MAX as usize,
                    Some(v) => self.numeric(v.clone())? as u32 as usize,
                };
                let mut out = vec![];
                if max == 0 {
                    return self.list(out);
                }
                if units.is_empty() {
                    if self.search(&re, &units, 0)?.is_none() {
                        out.push(Str(s.clone()));
                    }
                    return self.list(out);
                }
                let (mut p, mut q) = (0, 0);
                while q < units.len() {
                    let Some(caps) = self.search(&re, &units, q)? else {
                        break;
                    };
                    let (a, b) = caps[0].unwrap();
                    if a >= units.len() {
                        break;
                    }
                    if b == p {
                        q = a + 1;
                        continue;
                    }
                    out.push(text16(&units[p..a]));
                    if out.len() >= max {
                        return self.list(out);
                    }
                    for c in &caps[1..] {
                        out.push(c.map_or(Undefined, |(x, y)| text16(&units[x..y])));
                        if out.len() >= max {
                            return self.list(out);
                        }
                    }
                    if out.len() > 512 {
                        return Err("Array size limit".into());
                    }
                    p = b;
                    q = p;
                }
                out.push(text16(&units[p..]));
                self.list(out)
            }
            _ => Err("Unsupported RegExp string method".into()),
        }
    }
}

/// GetSubstitution: $$, $&, $`, $', $n, $nn and $<name>.
pub(super) fn expand(
    template: &str,
    caps: &[Option<(usize, usize)>],
    names: &[(Rc<str>, usize)],
    units: &[u16],
) -> Vec<u16> {
    let t: Vec<u16> = template.encode_utf16().collect();
    let (a, b) = caps[0].unwrap();
    let mut out = vec![];
    let mut i = 0;
    let group = |n: usize, out: &mut Vec<u16>| {
        if let Some(Some((x, y))) = caps.get(n) {
            out.extend_from_slice(&units[*x..*y]);
        }
    };
    while i < t.len() {
        if t[i] != b'$' as u16 || i + 1 >= t.len() {
            out.push(t[i]);
            i += 1;
            continue;
        }
        let c = t[i + 1];
        let digit = |u: u16| (b'0' as u16..=b'9' as u16).contains(&u);
        match c {
            0x24 => {
                out.push(0x24);
                i += 2;
            }
            0x26 => {
                out.extend_from_slice(&units[a..b]);
                i += 2;
            }
            0x60 => {
                out.extend_from_slice(&units[..a]);
                i += 2;
            }
            0x27 => {
                out.extend_from_slice(&units[b..]);
                i += 2;
            }
            c if digit(c) => {
                let one = (c - b'0' as u16) as usize;
                let two = t
                    .get(i + 2)
                    .filter(|u| digit(**u))
                    .map(|u| one * 10 + (*u - b'0' as u16) as usize);
                match two {
                    Some(n) if n >= 1 && n < caps.len() => {
                        group(n, &mut out);
                        i += 3;
                    }
                    _ if one >= 1 && one < caps.len() => {
                        group(one, &mut out);
                        i += 2;
                    }
                    _ => {
                        out.push(t[i]);
                        i += 1;
                    }
                }
            }
            0x3C if !names.is_empty() => {
                let Some(end) = t[i + 2..].iter().position(|u| *u == b'>' as u16) else {
                    out.push(t[i]);
                    i += 1;
                    continue;
                };
                let name = String::from_utf16_lossy(&t[i + 2..i + 2 + end]);
                if let Some((_, n)) = names.iter().find(|(k, _)| **k == *name) {
                    group(*n, &mut out);
                }
                i += end + 3;
            }
            _ => {
                out.push(t[i]);
                i += 1;
            }
        }
    }
    out
}
