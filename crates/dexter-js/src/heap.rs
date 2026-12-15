//! Reference values use indices in a per-page heap. Transaction snapshots
//! share immutable entries until the first write. No Rc points back to a
//! runtime, including through a captured function or self-referential array.
use super::*;

#[derive(Clone)]
pub(super) enum Cell {
    List(Vec<Value>),
    Record {
        parent: Option<usize>,
        fields: Vec<(Text, Value)>,
    },
    Promise {
        result: Option<(bool, Value)>,
        waiting: Vec<Reaction>,
    },
    /// A regular expression and its lastIndex.
    RegExp {
        re: Rc<super::regex::Regex>,
        last: Value,
    },
    /// Map or Set in insertion order. Keys use SameValueZero.
    Map {
        set: bool,
        entries: Vec<(Value, Value)>,
    },
}
#[derive(Clone)]
pub(super) struct Reaction {
    ok: Value,
    fail: Value,
    next: usize,
}
#[derive(Clone)]
pub(super) enum Job {
    Call(Value),
    Then(Reaction, bool, Value),
}
pub(super) fn index(key: &str) -> Option<usize> {
    if key.is_empty()
        || !key.bytes().all(|b| b.is_ascii_digit())
        || key.len() > 1 && key.starts_with('0')
    {
        return None;
    }
    key.parse().ok()
}
fn same_zero(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Num(x), Num(y)) => x == y || (x.is_nan() && y.is_nan()),
        _ => a.eq(b, false),
    }
}
impl Runtime {
    pub(super) fn alloc(&mut self, item: Cell) -> Result<usize> {
        let id = self
            .heap
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.heap.len());
        if id >= HEAP_LIMIT {
            return Err("Heap object limit".into());
        }
        self.extras.remove(&id);
        let entry = Some(Rc::new(item));
        if id == self.heap.len() {
            self.heap.push(entry)
        } else {
            self.heap[id] = entry
        }
        Ok(id)
    }
    pub(super) fn cell(&self, id: usize) -> &Cell {
        self.heap[id].as_deref().unwrap()
    }
    pub(super) fn write(&mut self, id: usize) -> &mut Cell {
        Rc::make_mut(self.heap[id].as_mut().unwrap())
    }
    pub(super) fn list(&mut self, items: Vec<Value>) -> Result<Value> {
        if items.len() > 512 {
            return Err("Array size limit".into());
        }
        Ok(Ref(self.alloc(Cell::List(items))?))
    }
    pub(super) fn record(&mut self, parent: Option<usize>) -> Result<Value> {
        Ok(Ref(self.alloc(Cell::Record {
            parent,
            fields: vec![],
        })?))
    }
    pub(super) fn lookup(&self, mut id: usize, key: &str) -> Result<Value> {
        for _ in 0..64 {
            match self.cell(id) {
                Cell::Record { parent, fields } => {
                    if let Some((_, v)) = fields.iter().find(|(k, _)| k.as_ref() == key) {
                        return Ok(v.clone());
                    }
                    if let Some(next) = parent {
                        id = *next
                    } else {
                        return Ok(Undefined);
                    }
                }
                Cell::List(items) if key == "length" => return Ok(Num(items.len() as f64)),
                Cell::List(items) => {
                    if index(key).is_none()
                        && let Some(e) = self.extras.get(&id)
                    {
                        id = *e;
                        continue;
                    }
                    return Ok(index(key)
                        .and_then(|i| items.get(i))
                        .cloned()
                        .unwrap_or(Undefined));
                }
                _ => return Ok(Undefined),
            }
        }
        Err("Prototype depth limit".into())
    }
    /// Own field without prototype lookup, including hidden keys.
    pub(super) fn own_get(&self, id: usize, key: &str) -> Result<Value> {
        Ok(match self.cell(id) {
            Cell::Record { fields, .. } => fields
                .iter()
                .find(|(k, _)| k.as_ref() == key)
                .map_or(Undefined, |(_, v)| v.clone()),
            _ => Undefined,
        })
    }
    pub(super) fn own(&self, id: usize, key: &str) -> bool {
        match self.cell(id) {
            Cell::Record { fields, .. } => {
                !key.starts_with('\0') && fields.iter().any(|(k, _)| k.as_ref() == key)
            }
            Cell::List(items) => {
                key == "length"
                    || index(key).is_some_and(|i| i < items.len())
                    || index(key).is_none()
                        && self.extras.get(&id).is_some_and(|e| self.own(*e, key))
            }
            _ => false,
        }
    }
    pub(super) fn has(&self, mut id: usize, key: &str) -> bool {
        // Inherited Object.prototype methods. Null-prototype objects differ.
        if matches!(
            key,
            "toString" | "hasOwnProperty" | "valueOf" | "constructor"
        ) {
            return true;
        }
        for _ in 0..64 {
            if self.own(id, key) {
                return true;
            }
            match self.cell(id) {
                Cell::Record {
                    parent: Some(p), ..
                } => id = *p,
                _ => return false,
            }
        }
        false
    }
    pub(super) fn remove(&mut self, id: usize, key: &str) -> Result<()> {
        if key.starts_with('\0') {
            return Ok(());
        }
        match self.write(id) {
            Cell::Record { fields, .. } => fields.retain(|(k, _)| k.as_ref() != key),
            Cell::List(items) => {
                if let Some(i) = index(key).filter(|i| *i < items.len()) {
                    items[i] = Undefined
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn assign(&mut self, id: usize, key: &str, value: Value) -> Result<()> {
        if key.len() > 128 {
            return Err("Property name limit".into());
        }
        // Named properties of an array live in a companion record.
        if matches!(self.cell(id), Cell::List(_)) && key != "length" && index(key).is_none() {
            let e = match self.extras.get(&id) {
                Some(e) => *e,
                None => {
                    let Ref(e) = self.record(None)? else {
                        unreachable!()
                    };
                    self.extras.insert(id, e);
                    e
                }
            };
            return self.assign(e, key, value);
        }
        match self.write(id) {
            Cell::Record { fields, .. } => {
                if let Some((_, v)) = fields.iter_mut().find(|(k, _)| k.as_ref() == key) {
                    *v = value
                } else if fields.len() < 256 {
                    fields.push((key.into(), value))
                } else {
                    return Err("Property count limit".into());
                }
            }
            Cell::List(items) if key == "length" => {
                let size = value.number();
                if !(0.0..=512.).contains(&size) || size.fract() != 0.0 {
                    return Err("Invalid array length limit".into());
                }
                items.resize(size as usize, Undefined)
            }
            Cell::List(items) => {
                let i = index(key)
                    .filter(|i| *i < 512)
                    .ok_or("Invalid or oversized array index limit")?;
                if i >= items.len() {
                    items.resize(i + 1, Undefined)
                }
                items[i] = value;
            }
            _ => return Err("Cannot write this object".into()),
        }
        Ok(())
    }
    /// Own enumerable string keys in ECMAScript order.
    pub(super) fn enumerable(&mut self, id: usize) -> Result<Vec<Text>> {
        Ok(match self.cell(id) {
            Cell::List(items) => {
                let mut keys: Vec<Text> = (0..items.len()).map(|i| i.to_string().into()).collect();
                if let Some(e) = self.extras.get(&id).copied() {
                    keys.extend(self.enumerable(e)?);
                }
                keys
            }
            Cell::Record { fields, .. } => {
                // Integer indices precede the remaining keys in insertion order.
                // 2^32 - 1 is an ordinary string key, never an array index.
                let mut keys: Vec<_> = fields
                    .iter()
                    .map(|(k, _)| k.clone())
                    .filter(|k| !k.starts_with('\0'))
                    .collect();
                keys.sort_by_key(|s| {
                    index(s)
                        .filter(|i| *i < u32::MAX as usize)
                        .unwrap_or(usize::MAX)
                });
                keys
            }
            _ => vec![],
        })
    }
    fn items(&self, id: usize) -> Vec<Value> {
        match self.cell(id) {
            Cell::List(items) => items.clone(),
            _ => vec![],
        }
    }
    fn index_arg(&mut self, v: Option<&Value>, len: usize, default: usize) -> Result<usize> {
        let Some(v) = v.filter(|v| !matches!(v, Undefined)) else {
            return Ok(default);
        };
        let n = self.numeric(v.clone())?;
        Ok(if n.is_nan() {
            0
        } else if n < 0. {
            (len as f64 + n.trunc()).max(0.) as usize
        } else {
            n.trunc().min(len as f64) as usize
        })
    }
    fn compare(&mut self, f: &Value, a: &Value, b: &Value, d: usize) -> Result<std::cmp::Ordering> {
        use std::cmp::Ordering::*;
        // Undefined always sorts last without calling the comparator.
        match (a, b) {
            (Undefined, Undefined) => return Ok(Equal),
            (Undefined, _) => return Ok(Greater),
            (_, Undefined) => return Ok(Less),
            _ => {}
        }
        if f.is_callable() {
            let r = self.invoke(f.clone(), &[a.clone(), b.clone()], d + 1)?;
            let n = self.numeric(r)?;
            return Ok(if n < 0. {
                Less
            } else if n > 0. {
                Greater
            } else {
                Equal
            });
        }
        let (x, y) = (self.stringify(a)?, self.stringify(b)?);
        Ok(x.encode_utf16().cmp(y.encode_utf16()))
    }
    // Stable merge sort with a fallible comparator.
    fn sort(&mut self, items: Vec<Value>, f: &Value, d: usize) -> Result<Vec<Value>> {
        let mut v = items;
        let mut width = 1;
        let n = v.len();
        while width < n {
            let mut out = Vec::with_capacity(n);
            let mut start = 0;
            while start < n {
                let mid = (start + width).min(n);
                let end = (start + 2 * width).min(n);
                let (mut i, mut j) = (start, mid);
                while i < mid && j < end {
                    if self.compare(f, &v[j], &v[i], d)?.is_lt() {
                        out.push(v[j].clone());
                        j += 1;
                    } else {
                        out.push(v[i].clone());
                        i += 1;
                    }
                }
                out.extend_from_slice(&v[i..mid]);
                out.extend_from_slice(&v[j..end]);
                start = end;
            }
            v = out;
            width *= 2;
        }
        Ok(v)
    }
    fn flatten(&mut self, items: &[Value], depth: f64, out: &mut Vec<Value>) -> Result<()> {
        for x in items {
            match x {
                Ref(i) if depth >= 1. && matches!(self.cell(*i), Cell::List(_)) => {
                    let inner = self.items(*i);
                    self.flatten(&inner, depth - 1., out)?;
                }
                _ => out.push(x.clone()),
            }
            if out.len() > 512 {
                return Err("Array size limit".into());
            }
        }
        Ok(())
    }
    pub(super) fn list_method(
        &mut self,
        id: usize,
        key: &str,
        args: &[Value],
        d: usize,
    ) -> Result<Value> {
        let len = self.items(id).len();
        self.spend(len / 8)?;
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Undefined);
        match key {
            "push" | "unshift" => {
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                if items.len() + args.len() > 512 {
                    return Err("Array size limit".into());
                }
                if key == "push" {
                    items.extend_from_slice(args);
                } else {
                    items.splice(0..0, args.iter().cloned());
                }
                Ok(Num(items.len() as f64))
            }
            "pop" | "shift" => {
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                Ok(if items.is_empty() {
                    Undefined
                } else if key == "pop" {
                    items.pop().unwrap()
                } else {
                    items.remove(0)
                })
            }
            "join" | "toString" => {
                let sep = match args.first() {
                    None | Some(Undefined) => ",".into(),
                    Some(v) if key == "join" => self.stringify(v)?,
                    _ => ",".into(),
                };
                let items = self.items(id);
                let mut s = String::new();
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        s.push_str(&sep)
                    }
                    if !v.nullish() && !matches!(v, Ref(j) if *j == id) {
                        s.push_str(&self.stringify(v)?)
                    }
                    if s.len() > STRING_LIMIT {
                        return Err("String length limit".into());
                    }
                }
                self.spend(len)?;
                Ok(Str(s.into()))
            }
            "includes" | "indexOf" | "lastIndexOf" => {
                let item = arg(0);
                let items = self.items(id);
                self.spend(len)?;
                Ok(match key {
                    "includes" => {
                        let from = self.index_arg(args.get(1), len, 0)?;
                        Bool(items[from..].iter().any(|v| same_zero(v, &item)))
                    }
                    "indexOf" => {
                        let from = self.index_arg(args.get(1), len, 0)?;
                        Num(items[from..]
                            .iter()
                            .position(|v| v.eq(&item, false))
                            .map_or(-1., |i| (i + from) as f64))
                    }
                    _ => Num(items
                        .iter()
                        .rposition(|v| v.eq(&item, false))
                        .map_or(-1., |i| i as f64)),
                })
            }
            "slice" => {
                let items = self.items(id);
                let a = self.index_arg(args.first(), len, 0)?;
                let b = self.index_arg(args.get(1), len, len)?;
                self.list(if a < b { items[a..b].to_vec() } else { vec![] })
            }
            "splice" => {
                let a = self.index_arg(args.first(), len, 0)?;
                let count = match args.get(1) {
                    None => len - a,
                    Some(v) => {
                        let n = self.numeric(v.clone())?;
                        if n.is_nan() {
                            0
                        } else {
                            n.clamp(0., (len - a) as f64) as usize
                        }
                    }
                };
                let insert = args.get(2..).unwrap_or(&[]).to_vec();
                if len - count + insert.len() > 512 {
                    return Err("Array size limit".into());
                }
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                let removed: Vec<_> = items.splice(a..a + count, insert).collect();
                self.list(removed)
            }
            "concat" => {
                let mut items = self.items(id);
                for a in args {
                    match a {
                        Ref(i) if matches!(self.cell(*i), Cell::List(_)) => {
                            items.extend(self.items(*i))
                        }
                        other => items.push(other.clone()),
                    }
                    if items.len() > 512 {
                        return Err("Array size limit".into());
                    }
                }
                self.list(items)
            }
            "reverse" => {
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                items.reverse();
                Ok(Ref(id))
            }
            "fill" => {
                let a = self.index_arg(args.get(1), len, 0)?;
                let b = self.index_arg(args.get(2), len, len)?;
                let v = arg(0);
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                for x in items.iter_mut().take(b).skip(a) {
                    *x = v.clone()
                }
                Ok(Ref(id))
            }
            "at" => {
                let n = self.numeric(arg(0))?;
                let n = if n.is_nan() { 0. } else { n.trunc() };
                let i = if n < 0. { len as f64 + n } else { n };
                let items = self.items(id);
                Ok(if i < 0. {
                    Undefined
                } else {
                    items.get(i as usize).cloned().unwrap_or(Undefined)
                })
            }
            "flat" => {
                let depth = match arg(0) {
                    Undefined => 1.,
                    v => self.numeric(v)?,
                };
                let items = self.items(id);
                let mut out = vec![];
                self.flatten(&items, depth.min(32.), &mut out)?;
                self.list(out)
            }
            "sort" | "toSorted" => {
                let f = arg(0);
                if !f.is_callable() && !matches!(f, Undefined) {
                    return self.throw(
                        "TypeError",
                        "The comparison function must be either a function or undefined",
                    );
                }
                let items = self.items(id);
                let sorted = self.sort(items, &f, d)?;
                if key == "toSorted" {
                    return self.list(sorted);
                }
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                *items = sorted;
                Ok(Ref(id))
            }
            "toReversed" => {
                let mut items = self.items(id);
                items.reverse();
                self.list(items)
            }
            "keys" | "values" | "entries" => {
                let items = self.items(id);
                let mut out = vec![];
                for (i, x) in items.into_iter().enumerate() {
                    out.push(match key {
                        "keys" => Num(i as f64),
                        "values" => x,
                        _ => self.list(vec![Num(i as f64), x])?,
                    });
                }
                self.list(out)
            }
            "map" | "filter" | "forEach" | "reduce" | "reduceRight" | "find" | "findIndex"
            | "findLast" | "findLastIndex" | "some" | "every" | "flatMap" => {
                let f = arg(0);
                if !f.is_callable() {
                    return self.throw(
                        "TypeError",
                        &format!("{} is not a function", self.describe(&f)),
                    );
                }
                let this = arg(1);
                let mut out = Vec::new();
                let reduce = key.starts_with("reduce");
                let mut acc = if reduce { args.get(1).cloned() } else { None };
                let backwards = matches!(key, "reduceRight" | "findLast" | "findLastIndex");
                for step in 0..len {
                    let i = if backwards { len - 1 - step } else { step };
                    let Cell::List(items) = self.cell(id) else {
                        unreachable!()
                    };
                    let Some(v) = items.get(i).cloned() else {
                        continue;
                    };
                    let idx = Num(i as f64);
                    if reduce {
                        acc = Some(if let Some(a) = acc {
                            self.invoke(f.clone(), &[a, v, idx, Ref(id)], d + 1)?
                        } else {
                            v
                        });
                        continue;
                    }
                    let value =
                        self.call_with(f.clone(), &[v.clone(), idx, Ref(id)], d + 1, this.clone())?;
                    match key {
                        "map" => out.push(value),
                        "filter" if value.truth() => out.push(v),
                        "flatMap" => {
                            let mut flat = vec![];
                            self.flatten(&[value], 1., &mut flat)?;
                            out.extend(flat);
                            if out.len() > 512 {
                                return Err("Array size limit".into());
                            }
                        }
                        "find" | "findLast" if value.truth() => return Ok(v),
                        "findIndex" | "findLastIndex" if value.truth() => {
                            return Ok(Num(i as f64));
                        }
                        "some" if value.truth() => return Ok(Bool(true)),
                        "every" if !value.truth() => return Ok(Bool(false)),
                        _ => {}
                    }
                }
                match key {
                    "reduce" | "reduceRight" => match acc {
                        Some(a) => Ok(a),
                        None => {
                            self.throw("TypeError", "Reduce of empty array with no initial value")
                        }
                    },
                    "forEach" | "find" | "findLast" => Ok(Undefined),
                    "findIndex" | "findLastIndex" => Ok(Num(-1.)),
                    "some" => Ok(Bool(false)),
                    "every" => Ok(Bool(true)),
                    _ => self.list(out),
                }
            }
            _ => self.throw("TypeError", &format!("array.{key} is not a function")),
        }
    }
    pub(super) fn map_method(
        &mut self,
        id: usize,
        key: &str,
        args: &[Value],
        d: usize,
    ) -> Result<Value> {
        let Cell::Map { set, entries } = self.cell(id) else {
            unreachable!()
        };
        let set = *set;
        let k = args.first().cloned().unwrap_or(Undefined);
        let pos = entries.iter().position(|(x, _)| same_zero(x, &k));
        let n = entries.len();
        self.spend(n / 8)?;
        let Cell::Map { entries, .. } = self.cell(id) else {
            unreachable!()
        };
        match (key, set) {
            ("get", false) => Ok(pos.map_or(Undefined, |i| entries[i].1.clone())),
            ("has", _) => Ok(Bool(pos.is_some())),
            ("set", false) | ("add", true) => {
                let v = if set {
                    Undefined
                } else {
                    args.get(1).cloned().unwrap_or(Undefined)
                };
                // -0 is stored as +0.
                let k = if let Num(n) = k { Num(n + 0.0) } else { k };
                let Cell::Map { entries, .. } = self.write(id) else {
                    unreachable!()
                };
                match pos {
                    Some(i) => entries[i].1 = v,
                    None => {
                        if entries.len() >= 512 {
                            return Err("Map size limit".into());
                        }
                        entries.push((k, v))
                    }
                }
                Ok(Ref(id))
            }
            ("delete", _) => {
                let Cell::Map { entries, .. } = self.write(id) else {
                    unreachable!()
                };
                Ok(Bool(pos.map(|i| entries.remove(i)).is_some()))
            }
            ("clear", _) => {
                let Cell::Map { entries, .. } = self.write(id) else {
                    unreachable!()
                };
                entries.clear();
                Ok(Undefined)
            }
            ("forEach", _) => {
                let f = k;
                let mut i = 0;
                loop {
                    let Cell::Map { entries, .. } = self.cell(id) else {
                        unreachable!()
                    };
                    let Some((key, v)) = entries.get(i).cloned() else {
                        break;
                    };
                    let v = if set { key.clone() } else { v };
                    self.invoke(f.clone(), &[v, key, Ref(id)], d + 1)?;
                    i += 1;
                }
                Ok(Undefined)
            }
            ("keys" | "values" | "entries", _) => {
                let list: Vec<_> = entries.clone();
                let mut out = vec![];
                for (key2, v) in list {
                    out.push(match key {
                        "keys" => key2,
                        "values" if set => key2,
                        "values" => v,
                        _ if set => self.list(vec![key2.clone(), key2])?,
                        _ => self.list(vec![key2, v])?,
                    });
                }
                self.list(out)
            }
            _ => self.throw("TypeError", &format!("map.{key} is not a function")),
        }
    }
    pub(super) fn enqueue(&mut self, job: Job) -> Result<()> {
        if self.jobs.len() >= 256 {
            return Err("Microtask queue limit".into());
        }
        self.jobs.push_back(job);
        Ok(())
    }
    pub(super) fn promise(&mut self, ok: bool, value: Value) -> Result<Value> {
        if ok
            && let Ref(id) = value
            && matches!(self.cell(id), Cell::Promise { .. })
        {
            return Ok(value);
        }
        let id = self.alloc(Cell::Promise {
            result: None,
            waiting: vec![],
        })?;
        self.settle(id, ok, value)?;
        Ok(Ref(id))
    }
    fn subscribe(&mut self, id: usize, r: Reaction) -> Result<()> {
        match self.cell(id) {
            Cell::Promise {
                result: Some((ok, v)),
                ..
            } => self.enqueue(Job::Then(r, *ok, v.clone())),
            Cell::Promise { result: None, .. } => {
                let Cell::Promise { waiting, .. } = self.write(id) else {
                    unreachable!()
                };
                if waiting.len() >= 128 {
                    return Err("Promise handler limit".into());
                }
                waiting.push(r);
                Ok(())
            }
            _ => Err("Expected promise".into()),
        }
    }
    pub(super) fn then(&mut self, id: usize, ok: Value, fail: Value) -> Result<Value> {
        let next = self.alloc(Cell::Promise {
            result: None,
            waiting: vec![],
        })?;
        self.subscribe(id, Reaction { ok, fail, next })?;
        Ok(Ref(next))
    }
    /// Settle a promise created by `new Promise` unless already resolved.
    pub(super) fn resolve_once(&mut self, id: usize, ok: bool, value: Value) -> Result<()> {
        if let Cell::Promise {
            result: None,
            waiting,
        } = self.cell(id)
            && !waiting.iter().any(|r| r.next == usize::MAX)
        {
            // Mark as locked in so a second resolve call is ignored.
            let Cell::Promise { waiting, .. } = self.write(id) else {
                unreachable!()
            };
            waiting.push(Reaction {
                ok: Undefined,
                fail: Undefined,
                next: usize::MAX,
            });
            self.settle(id, ok, value)
        } else {
            Ok(())
        }
    }
    fn settle(&mut self, id: usize, ok: bool, value: Value) -> Result<()> {
        if ok
            && let Ref(from) = value
            && matches!(self.cell(from), Cell::Promise { .. })
        {
            if from == id {
                return Err("Cyclic promise resolution limit".into());
            }
            return self.subscribe(
                from,
                Reaction {
                    ok: Undefined,
                    fail: Undefined,
                    next: id,
                },
            );
        }
        let Cell::Promise { result, waiting } = self.write(id) else {
            unreachable!()
        };
        if result.is_some() {
            return Ok(());
        }
        *result = Some((ok, value.clone()));
        for r in std::mem::take(waiting) {
            if r.next != usize::MAX {
                self.enqueue(Job::Then(r, ok, value.clone()))?
            }
        }
        Ok(())
    }
    /// Promise.all, allSettled, race and any.
    pub(super) fn combine(&mut self, name: &str, input: &Value) -> Result<Value> {
        let items = self.iterate(input)?;
        let result = self.alloc(Cell::Promise {
            result: None,
            waiting: vec![],
        })?;
        let mode: Text = name.trim_start_matches("Promise.").into();
        let values = self.list(vec![Undefined; items.len()])?;
        let state = self.list(vec![
            Ref(result),
            values.clone(),
            Num(items.len() as f64),
            Str(mode.clone()),
        ])?;
        if items.is_empty() {
            match &*mode {
                "all" | "allSettled" => self.settle(result, true, values)?,
                "any" => {
                    let e = self.make_error("Error", "All promises were rejected")?;
                    self.settle(result, false, e)?
                }
                _ => {}
            }
        }
        for (i, item) in items.into_iter().enumerate() {
            let p = self.promise(true, item)?;
            let Ref(pid) = p else { unreachable!() };
            let ok = Bound(Rc::new((
                Builtin("\0step"),
                state.clone(),
                vec![Bool(true), Num(i as f64)],
            )));
            let fail = Bound(Rc::new((
                Builtin("\0step"),
                state.clone(),
                vec![Bool(false), Num(i as f64)],
            )));
            self.then(pid, ok, fail)?;
        }
        Ok(Ref(result))
    }
    pub(super) fn combine_step(&mut self, state: Value, args: &[Value]) -> Result<Value> {
        let Ref(sid) = state else {
            return Err("Invalid combinator".into());
        };
        let s = self.items(sid);
        let (Ref(result), Ref(values), Num(left), Str(mode)) = (&s[0], &s[1], &s[2], &s[3]) else {
            return Err("Invalid combinator".into());
        };
        let (result, values, left, mode) = (*result, *values, *left, mode.clone());
        let ok = args.first().is_some_and(Value::truth);
        let i = args.get(1).map_or(0, |v| v.number() as usize);
        let v = args.get(2).cloned().unwrap_or(Undefined);
        let finish = |rt: &mut Self, value: Value| -> Result<bool> {
            rt.assign(values, &i.to_string(), value)?;
            let left = left - 1.;
            rt.assign(sid, "2", Num(left))?;
            Ok(left == 0.)
        };
        match (&*mode, ok) {
            ("all", true) => {
                if finish(self, v)? {
                    self.settle(result, true, Ref(values))?;
                }
            }
            ("all" | "race", false) | ("race" | "any", true) => self.settle(result, ok, v)?,
            ("allSettled", _) => {
                let rec = self.record(None)?;
                self.set(
                    rec.clone(),
                    "status",
                    Str(if ok { "fulfilled" } else { "rejected" }.into()),
                )?;
                self.set(rec.clone(), if ok { "value" } else { "reason" }, v)?;
                if finish(self, rec)? {
                    self.settle(result, true, Ref(values))?;
                }
            }
            ("any", false) if finish(self, v)? => {
                let e = self.make_error("Error", "All promises were rejected")?;
                self.set(e.clone(), "errors", Ref(values))?;
                self.settle(result, false, e)?;
            }
            _ => {}
        }
        Ok(Undefined)
    }
    pub(super) fn drain(&mut self) -> Result<()> {
        let mut steps = 0;
        while let Some(job) = self.jobs.pop_front() {
            steps += 1;
            if steps > 256 {
                return Err("Microtask step limit".into());
            }
            self.tick(0)?;
            match job {
                Job::Call(f) => {
                    self.invoke(f, &[], 0)?;
                }
                Job::Then(r, ok, v) => {
                    let cb = if ok { r.ok } else { r.fail };
                    if cb.is_callable() {
                        match self.invoke(cb, &[v], 0) {
                            Ok(val) => self.settle(r.next, true, val)?,
                            Err(e) if !fatal(&e) => {
                                // A throwing handler rejects the derived promise.
                                let reason = match self.thrown.take() {
                                    Some(x) => x,
                                    None => self.internal_error(&e)?,
                                };
                                self.settle(r.next, false, reason)?
                            }
                            Err(e) => return Err(e),
                        }
                    } else {
                        self.settle(r.next, ok, v)?
                    }
                }
            }
        }
        Ok(())
    }
    // Values may form cycles across scopes, methods, arrays and prototypes.
    // Tasks drain the queue before this walk. No recursion on the Rust stack.
    pub(super) fn collect(&mut self) {
        debug_assert!(self.jobs.is_empty());
        enum Edge {
            Env(usize),
            Object(usize),
        }
        let mut todo = vec![Edge::Env(0)];
        fn trace(v: &Value, work: &mut Vec<Edge>) {
            match v {
                Fn(f) => {
                    work.push(Edge::Env(f.scope));
                    if let Some(h) = f.home {
                        work.push(Edge::Object(h))
                    }
                }
                Ref(id) => work.push(Edge::Object(*id)),
                Bound(b) => {
                    trace(&b.0, work);
                    trace(&b.1, work);
                    for x in &b.2 {
                        trace(x, work)
                    }
                }
                Accessor(pair) => {
                    trace(&pair.0, work);
                    trace(&pair.1, work);
                }
                _ => (),
            }
        }
        for t in self.timers.values() {
            trace(&t.callback, &mut todo)
        }
        let (mut roots, mut envs) = (vec![], vec![]);
        self.trace_conts(&mut roots, &mut envs);
        for v in &roots {
            trace(v, &mut todo)
        }
        todo.extend(envs.into_iter().map(Edge::Env));
        for id in self.protos.values() {
            todo.push(Edge::Object(*id))
        }
        for el in self.elements.values() {
            for v in el
                .listeners
                .iter()
                .map(|l| &l.f)
                .chain(el.handlers.values())
            {
                trace(v, &mut todo)
            }
        }
        let mut env = vec![false; self.scopes.len()];
        let mut live = vec![false; self.heap.len()];
        while let Some(edge) = todo.pop() {
            match edge {
                Edge::Env(i) => {
                    if i >= env.len() || std::mem::replace(&mut env[i], true) {
                        continue;
                    }
                    let Some(scope) = self.scopes[i].as_ref() else {
                        continue;
                    };
                    if let Some(p) = scope.parent {
                        todo.push(Edge::Env(p))
                    }
                    for (v, _) in scope.vars.values() {
                        trace(v, &mut todo)
                    }
                }
                Edge::Object(i) => {
                    if i >= live.len() || std::mem::replace(&mut live[i], true) {
                        continue;
                    }
                    let Some(cell) = self.heap[i].as_deref() else {
                        continue;
                    };
                    match cell {
                        Cell::List(items) => {
                            for v in items {
                                trace(v, &mut todo)
                            }
                            if let Some(e) = self.extras.get(&i) {
                                todo.push(Edge::Object(*e))
                            }
                        }
                        Cell::RegExp { last, .. } => trace(last, &mut todo),
                        Cell::Record { parent, fields } => {
                            if let Some(p) = parent {
                                todo.push(Edge::Object(*p))
                            }
                            for (_, v) in fields {
                                trace(v, &mut todo)
                            }
                        }
                        Cell::Promise { result, waiting } => {
                            if let Some((_, v)) = result {
                                trace(v, &mut todo)
                            }
                            for r in waiting {
                                trace(&r.ok, &mut todo);
                                trace(&r.fail, &mut todo);
                                if r.next != usize::MAX {
                                    todo.push(Edge::Object(r.next))
                                }
                            }
                        }
                        Cell::Map { entries, .. } => {
                            for (k, v) in entries {
                                trace(k, &mut todo);
                                trace(v, &mut todo)
                            }
                        }
                    }
                }
            }
        }
        for (slot, keep) in self.scopes.iter_mut().zip(env) {
            if !keep {
                *slot = None
            }
        }
        self.extras.retain(|l, _| live.get(*l) == Some(&true));
        for (slot, keep) in self.heap.iter_mut().zip(live) {
            if !keep {
                *slot = None
            }
        }
        while self.heap.last().is_some_and(Option::is_none) {
            self.heap.pop();
        }
        while self.scopes.len() > 1 && self.scopes.last().is_some_and(Option::is_none) {
            self.scopes.pop();
        }
    }
}
