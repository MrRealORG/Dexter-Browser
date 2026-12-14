//! Dexter's experimental, offline JavaScript subset. No filesystem, network,
//! native calls, dynamic code execution or ambient access to a browser host.
mod heap;
mod syntax;
use heap::{Cell, Job};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};
use syntax::{Id, Node, Program};
type Result<T> = std::result::Result<T, String>;
type Text = Rc<str>;
const STRING_LIMIT: usize = 8192;
const MAX_ELEMENTS: usize = 256;

#[derive(Clone)]
struct Function {
    code: Rc<Program>,
    at: Id,
    scope: usize,
}
#[derive(Clone)]
enum Value {
    Undefined,
    Null,
    Bool(bool),
    Num(f64),
    Str(Text),
    Element(Text),
    Fn(Rc<Function>),
    Document,
    Console,
    Convert(bool),
    Event(Text),
    Schedule(bool),
    Cancel,
    Ref(usize),
    ArrayClass,
    ObjectClass,
    PromiseClass,
    Queue,
    Classes(Text),
}
use Value::*;
impl Value {
    fn truth(&self) -> bool {
        match self {
            Null | Undefined => false,
            Bool(b) => *b,
            Num(n) => *n != 0.0 && !n.is_nan(),
            Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    fn number(&self) -> f64 {
        match self {
            Null => 0.,
            Bool(b) => u8::from(*b) as f64,
            Num(n) => *n,
            Str(s) if s.trim().is_empty() => 0.,
            Str(s) => s.trim().parse().unwrap_or(f64::NAN),
            _ => f64::NAN,
        }
    }
    fn string(&self) -> Text {
        match self {
            Null => "null".into(),
            Undefined => "undefined".into(),
            Bool(b) => b.to_string().into(),
            Num(n) if *n == 0. => "0".into(),
            Num(n) if n.is_infinite() => {
                if n.is_sign_negative() {
                    "-Infinity".into()
                } else {
                    "Infinity".into()
                }
            }
            Num(n) => n.to_string().into(),
            Str(s) => s.clone(),
            Element(_) => "[object HTMLElement]".into(),
            _ => "[object Object]".into(),
        }
    }
    fn eq(&self, other: &Self, loose: bool) -> bool {
        match (self, other) {
            (Null, Null) | (Undefined, Undefined) | (Console, Console) | (Document, Document) => {
                true
            }
            (Undefined, Null) | (Null, Undefined) => loose,
            (Num(a), Num(b)) => a == b,
            (Bool(a), Bool(b)) => a == b,
            (Str(a), Str(b)) | (Element(a), Element(b)) => a == b,
            (Ref(a), Ref(b)) => a == b,
            (Fn(a), Fn(b)) => Rc::ptr_eq(a, b),
            (Str(_) | Num(_) | Bool(_), Str(_) | Num(_) | Bool(_)) if loose => {
                self.number() == other.number()
            }
            _ => false,
        }
    }
}
fn binary(op: &str, a: Value, b: Value) -> Result<Value> {
    if op == "+" && (matches!(a, Str(_)) || matches!(b, Str(_))) {
        let (l, r) = (a.string(), b.string());
        if l.len() + r.len() > STRING_LIMIT {
            return Err("String length limit".into());
        }
        return Ok(Str(format!("{l}{r}").into()));
    }
    if matches!(op, "===" | "!==" | "==" | "!=") {
        return Ok(Bool(a.eq(&b, op.len() == 2) ^ op.starts_with('!')));
    }
    if matches!(op, "<" | ">" | "<=" | ">=") {
        let cmp = match (&a, &b) {
            (Str(l), Str(r)) => l.encode_utf16().partial_cmp(r.encode_utf16()),
            _ => a.number().partial_cmp(&b.number()),
        };
        return Ok(Bool(cmp.is_some_and(|ord| match op {
            "<" => ord.is_lt(),
            ">" => ord.is_gt(),
            "<=" => ord.is_le(),
            _ => ord.is_ge(),
        })));
    }
    let (l, r) = (a.number(), b.number());
    Ok(Num(match op {
        "+" => l + r,
        "-" => l - r,
        "*" => l * r,
        "/" => l / r,
        "%" => l % r,
        _ => return Err("Unsupported operator".into()),
    }))
}

#[derive(Default, Clone)]
struct Scope {
    parent: Option<usize>,
    vars: BTreeMap<Text, (Value, bool)>,
}
#[derive(Clone)]
struct ElementData {
    text: Option<Text>,
    class: Text,
    onclick: Option<Value>,
    listeners: Vec<Value>,
}
/// One literal DOM write from the most recent successful task.
pub struct Edit<'a> {
    /// HTML id.
    pub id: &'a str,
    /// Updated plain text for a leaf element.
    pub text: Option<&'a str>,
    /// Updated class attribute.
    pub class: Option<&'a str>,
}
#[derive(Clone)]
struct Timer {
    callback: Rc<Function>,
    due: u64,
    interval: Option<u64>,
}

/// A fresh runtime belongs to exactly one explicitly enabled local document.
#[derive(Clone)]
pub struct Runtime {
    heap: Vec<Option<Rc<Cell>>>,
    jobs: VecDeque<Job>,
    scopes: Vec<Option<Scope>>,
    elements: BTreeMap<Text, ElementData>,
    dirty: BTreeMap<Text, (bool, bool)>,
    fuel: usize,
    log: Text,
    bytes: usize,
    now: u64,
    next_id: u32,
    timers: BTreeMap<u32, Timer>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            heap: vec![],
            jobs: VecDeque::new(),
            scopes: vec![Some(Scope::default())],
            elements: BTreeMap::new(),
            dirty: BTreeMap::new(),
            fuel: 0,
            log: "".into(),
            bytes: 0,
            now: 0,
            next_id: 0,
            timers: BTreeMap::new(),
        }
    }
}
impl Runtime {
    /// Advance the monotonic session clock in milliseconds. No code runs here.
    pub fn advance(&mut self, now: u64) {
        self.now = self.now.max(now)
    }
    /// Earliest scheduled wake-up relative to the session start.
    pub fn deadline(&self) -> Option<u64> {
        self.timers.values().map(|t| t.due).min()
    }
    /// Remove the first due timer if the host rejected the task's edits.
    pub fn cancel_due(&mut self) {
        if let Some((&id, _)) = self
            .timers
            .iter()
            .filter(|(_, t)| t.due <= self.now)
            .min_by_key(|(_, t)| t.due)
        {
            self.timers.remove(&id);
            self.collect();
        }
    }
    /// Dispatch at most one callback, skipping missed repeats after a pause.
    /// Remove failing timers before reporting an error to the host.
    pub fn fire(&mut self) -> Result<bool> {
        let Some((&id, _)) = self
            .timers
            .iter()
            .filter(|(_, t)| t.due <= self.now)
            .min_by_key(|(_, t)| t.due)
        else {
            return Ok(false);
        };
        let timer = self.timers.remove(&id).unwrap();
        let result = self.task(|rt| {
            let callback = timer.callback.clone();
            if let Some(period) = timer.interval {
                rt.timers.insert(
                    id,
                    Timer {
                        due: rt.now.saturating_add(period),
                        ..timer
                    },
                );
            }
            rt.invoke(Fn(callback), &[], 0)?;
            Ok(())
        });
        if result.is_err() {
            self.collect()
        }
        result.map(|_| true)
    }
    /// Register a named element. Only a plain text leaf receives a text slot.
    pub fn register(&mut self, id: &str, text: Option<&str>, class: &str) -> Result<()> {
        if self.elements.len() >= MAX_ELEMENTS
            || id.is_empty()
            || id.len() > 128
            || class.len() > STRING_LIMIT
            || text.is_some_and(|t| t.len() > STRING_LIMIT)
        {
            return Err("Local DOM size limit".into());
        }
        if self.elements.contains_key(id) {
            return Err("Duplicate element ID".into());
        }
        self.elements.insert(
            id.into(),
            ElementData {
                text: text.map(Into::into),
                class: class.into(),
                onclick: None,
                listeners: vec![],
            },
        );
        Ok(())
    }
    /// Execute a classic script as one transaction. Failed tasks leave no edits.
    pub fn run(&mut self, src: &str) -> Result<()> {
        if src.len() > 32768 - self.bytes {
            return Err("32 KiB script limit".into());
        }
        let p = Rc::new(syntax::parse(src)?);
        self.task(|rt| {
            rt.bytes += src.len();
            rt.exec(&p, p.root, 0, 0)?;
            Ok(())
        })
    }
    /// Dispatch a direct click with a fresh execution budget.
    pub fn click(&mut self, id: &str) -> Result<()> {
        self.task(|rt| {
            let el = rt.elements.get(id).ok_or("Missing target")?;
            let listeners: Vec<_> = el
                .onclick
                .iter()
                .chain(el.listeners.iter())
                .cloned()
                .collect();
            let event = Event(id.into());
            for f in listeners {
                rt.call_with(f, std::slice::from_ref(&event), 0, Element(id.into()))?;
            }
            Ok(())
        })
    }
    /// Whether a DOM node has a direct handler.
    pub fn listens(&self, id: &str) -> bool {
        self.elements
            .get(id)
            .is_some_and(|e| e.onclick.is_some() || !e.listeners.is_empty())
    }
    /// Last console.log line, capped and cleared on navigation.
    pub fn log(&self) -> &str {
        &self.log
    }
    /// Enumerate only properties written during the last successful task.
    pub fn edits(&self) -> impl Iterator<Item = Edit<'_>> {
        self.dirty.iter().map(|(id, (t, c))| {
            let e = &self.elements[id];
            Edit {
                id,
                text: if *t { e.text.as_deref() } else { None },
                class: c.then_some(&e.class),
            }
        })
    }
    fn task(&mut self, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let mut next = self.clone();
        next.dirty.clear();
        next.fuel = 20000;
        f(&mut next)?;
        next.drain()?;
        next.collect();
        *self = next;
        Ok(())
    }
    fn scope(&mut self, parent: usize) -> Result<usize> {
        let slot = self
            .scopes
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.scopes.len());
        if slot >= 512 {
            return Err("Scope limit".into());
        }
        let scope = Some(Scope {
            parent: Some(parent),
            vars: BTreeMap::new(),
        });
        if slot == self.scopes.len() {
            self.scopes.push(scope)
        } else {
            self.scopes[slot] = scope
        }
        Ok(slot)
    }
    fn tick(&mut self, d: usize) -> Result<()> {
        if d > 48 {
            return Err("Evaluation depth limit".into());
        }
        self.fuel = self.fuel.checked_sub(1).ok_or("Execution step limit")?;
        Ok(())
    }
    fn find(&self, mut scope: usize, key: &str) -> Option<usize> {
        loop {
            let frame = self.scopes[scope].as_ref()?;
            if frame.vars.contains_key(key) {
                return Some(scope);
            }
            scope = frame.parent?;
        }
    }
    fn get(&self, s: usize, key: &str) -> Result<Value> {
        if let Some(i) = self.find(s, key) {
            return Ok(self.scopes[i].as_ref().unwrap().vars[key].0.clone());
        }
        Ok(match key {
            "true" => Bool(true),
            "false" => Bool(false),
            "null" => Null,
            "undefined" => Undefined,
            "document" => Document,
            "console" => Console,
            "Object" => ObjectClass,
            "Array" => ArrayClass,
            "Promise" => PromiseClass,
            "queueMicrotask" => Queue,
            "Number" => Convert(true),
            "setTimeout" => Schedule(false),
            "setInterval" => Schedule(true),
            "clearTimeout" | "clearInterval" => Cancel,
            "String" => Convert(false),
            _ => return Err(format!("Unknown name {key}")),
        })
    }
    fn exec(&mut self, p: &Rc<Program>, at: Id, s: usize, d: usize) -> Result<Option<Value>> {
        self.tick(d)?;
        match &p.code[at] {
            Node::Block(body) => {
                let frame = if at != p.root
                    && body.iter().any(|i| matches!(p.code[*i], Node::Declare(..)))
                {
                    self.scope(s)?
                } else {
                    s
                };
                for id in body {
                    if let Some(v) = self.exec(p, *id, frame, d + 1)? {
                        return Ok(Some(v));
                    }
                }
            }
            Node::Declare(key, rhs, fixed) => {
                let v = if let Some(id) = rhs {
                    self.eval(p, *id, s, d + 1)?
                } else {
                    Undefined
                };
                let vars = &mut self.scopes[s].as_mut().unwrap().vars;
                if vars.len() >= 128 || vars.contains_key(key.as_ref()) {
                    return Err(format!("Duplicate binding or variable limit at {key}"));
                }
                vars.insert(key.clone(), (v, *fixed));
            }
            Node::Return(rhs) => {
                return Ok(Some(if let Some(id) = rhs {
                    self.eval(p, *id, s, d + 1)?
                } else {
                    Undefined
                }));
            }
            Node::Expr(expr) => {
                self.eval(p, *expr, s, d + 1)?;
            }
            Node::If(test, yes, no) => {
                if self.eval(p, *test, s, d + 1)?.truth() {
                    return self.exec(p, *yes, s, d + 1);
                }
                if let Some(id) = no {
                    return self.exec(p, *id, s, d + 1);
                }
            }
            Node::For(init, test, step, body) => {
                let scoped = matches!(p.code[*init], Node::Declare(..));
                let mut env = if scoped { self.scope(s)? } else { s };
                self.exec(p, *init, env, d + 1)?;
                loop {
                    self.tick(d)?;
                    if let Some(test) = test
                        && !self.eval(p, *test, env, d + 1)?.truth()
                    {
                        break;
                    }
                    if let Some(v) = self.exec(p, *body, env, d + 1)? {
                        return Ok(Some(v));
                    }
                    if scoped {
                        let next = self.scope(s)?;
                        self.scopes[next] = self.scopes[env].clone();
                        env = next;
                    }
                    if let Some(step) = step {
                        self.eval(p, *step, env, d + 1)?;
                    }
                }
            }
            Node::While(test, body) => {
                while self.eval(p, *test, s, d + 1)?.truth() {
                    if let Some(v) = self.exec(p, *body, s, d + 1)? {
                        return Ok(Some(v));
                    }
                }
            }
            _ => return Err("Expected statement".into()),
        }
        Ok(None)
    }
    fn invoke(&mut self, f: Value, args: &[Value], d: usize) -> Result<Value> {
        self.call_with(f, args, d, Undefined)
    }
    fn call_with(&mut self, f: Value, args: &[Value], d: usize, receiver: Value) -> Result<Value> {
        self.tick(d)?;
        if let Queue = f {
            let Some(cb @ Fn(_)) = args.first() else {
                return Err("Expected microtask function".into());
            };
            self.enqueue(Job::Call(cb.clone()))?;
            return Ok(Undefined);
        }
        if let Schedule(repeat) = f {
            let Some(Fn(callback)) = args.first() else {
                return Err("Expected timer function".into());
            };
            if self.timers.len() >= 32 || args.len() > 2 {
                return Err("Timer limit or extra arguments".into());
            }
            let delay = (args.get(1).map_or(0., Value::number) as u64).clamp(16, 86_400_000);
            self.next_id = self.next_id.checked_add(1).ok_or("Timer ID limit")?;
            self.timers.insert(
                self.next_id,
                Timer {
                    callback: callback.clone(),
                    due: self.now.saturating_add(delay),
                    interval: repeat.then_some(delay),
                },
            );
            return Ok(Num(self.next_id.into()));
        }
        if let Cancel = f {
            if let Some(id) = args.first() {
                self.timers.remove(&(id.number() as u32));
            }
            return Ok(Undefined);
        }
        if let Convert(number) = f {
            return Ok(match (number, args.first()) {
                (true, Some(v)) => Num(v.number()),
                (true, None) => Num(0.),
                (false, Some(v)) => Str(v.string()),
                (false, None) => Str("".into()),
            });
        }
        let Fn(f) = f else {
            return Err("Value is not a function".into());
        };
        let Node::Function(names, body, inline, arrow) = &f.code.code[f.at] else {
            unreachable!()
        };
        let frame = self.scope(f.scope)?;
        let vars = &mut self.scopes[frame].as_mut().unwrap().vars;
        if !arrow {
            vars.insert("this".into(), (receiver, true));
        }
        for (i, name) in names.iter().enumerate() {
            vars.insert(
                name.clone(),
                (args.get(i).cloned().unwrap_or(Undefined), false),
            );
        }
        if *inline {
            self.eval(&f.code, *body, frame, d + 1)
        } else {
            Ok(self
                .exec(&f.code, *body, frame, d + 1)?
                .unwrap_or(Undefined))
        }
    }
    fn property(&self, v: &Value, key: &str) -> Result<Value> {
        Ok(match (v, key) {
            (Ref(id), key) => return self.lookup(*id, key),
            (Element(id), "classList") => Classes(id.clone()),
            (Element(id), "textContent") => Str(self.elements[id]
                .text
                .clone()
                .ok_or("textContent needs a text leaf")?),
            (Element(id), "className") => Str(self.elements[id].class.clone()),
            (Element(id), "id") => Str(id.clone()),
            (Element(id), "onclick") => self.elements[id].onclick.clone().unwrap_or(Null),
            (Event(id), "target" | "currentTarget") => Element(id.clone()),
            (Event(_), "type") => Str("click".into()),
            (Str(s), "length") => Num(s.encode_utf16().count() as f64),
            _ => return Err(format!("Cannot read property {key}")),
        })
    }
    fn set(&mut self, v: Value, key: &str, val: Value) -> Result<()> {
        if let Ref(id) = v {
            return self.assign(id, key, val);
        }
        let Element(id) = v else {
            return Err("Expected an element".into());
        };
        let el = self.elements.get_mut(&id).unwrap();
        match key {
            "textContent" if el.text.is_some() => {
                el.text = Some(if matches!(val, Null) {
                    "".into()
                } else {
                    val.string()
                });
                self.dirty.entry(id).or_default().0 = true
            }
            "className" => {
                el.class = val.string();
                self.dirty.entry(id).or_default().1 = true
            }
            "onclick" => {
                el.onclick = match val {
                    Null => None,
                    Fn(_) => Some(val),
                    _ => return Err("Expected click function".into()),
                }
            }
            _ => {
                return Err(format!(
                    "Cannot write {key}. Text changes require a text leaf"
                ));
            }
        }
        Ok(())
    }
    fn method(&mut self, target: Value, key: &str, args: &[Value], d: usize) -> Result<Value> {
        match (target, key, args) {
            (ObjectClass, "create", [Null]) => self.record(None),
            (ObjectClass, "create", [Ref(id)]) => self.record(Some(*id)),
            (ObjectClass, "keys", [Ref(id)]) => self.keys(*id),
            (ObjectClass, "getPrototypeOf", [Ref(id)]) => match self.cell(*id) {
                Cell::Record { parent, .. } => Ok(parent.map_or(Null, Ref)),
                _ => Err("Expected record".into()),
            },
            (ArrayClass, "isArray", _) => Ok(Bool(
                matches!(args.first(),Some(Ref(i)) if matches!(self.cell(*i),Cell::List(_))),
            )),
            (PromiseClass, "resolve" | "reject", _) => {
                self.promise(key == "resolve", args.first().cloned().unwrap_or(Undefined))
            }
            (Ref(id), "then" | "catch", _) if matches!(self.cell(id), Cell::Promise { .. }) => {
                let f = args.first().cloned().unwrap_or(Undefined);
                if key == "catch" {
                    self.then(id, Undefined, f)
                } else {
                    self.then(id, f, args.get(1).cloned().unwrap_or(Undefined))
                }
            }
            (Ref(id), _, _)
                if key.parse::<usize>().is_err() && matches!(self.cell(id), Cell::List(_)) =>
            {
                self.list_method(id, key, args, d)
            }
            (Classes(id), "add" | "remove" | "contains" | "toggle", [Str(word), ..]) => {
                if word.is_empty() || word.chars().any(|c| c.is_ascii_whitespace()) {
                    return Err("Invalid class token".into());
                }
                let class = self.elements[&id].class.clone();
                let mut tokens: Vec<_> = class.split_ascii_whitespace().collect();
                let present = tokens.contains(&word.as_ref());
                if key == "contains" {
                    return Ok(Bool(present));
                }
                let keep = match key {
                    "toggle" => args.get(1).map_or(!present, Value::truth),
                    "add" => true,
                    _ => false,
                };
                if keep != present {
                    if keep {
                        tokens.push(word)
                    } else {
                        tokens.retain(|x| *x != word.as_ref())
                    }
                    let new = tokens.join(" ");
                    if new.len() > STRING_LIMIT {
                        return Err("String length limit".into());
                    }
                    self.set(Element(id), "className", Str(new.into()))?;
                }
                Ok(if key == "toggle" {
                    Bool(keep)
                } else {
                    Undefined
                })
            }
            (Document, "getElementById" | "querySelector", [Str(query)]) => {
                let id = if key == "querySelector" {
                    query
                        .strip_prefix('#')
                        .ok_or("Only #id selectors are implemented")?
                } else {
                    query
                };
                Ok(self
                    .elements
                    .get_key_value(id)
                    .map_or(Null, |(id, _)| Element(id.clone())))
            }
            (Element(id), "addEventListener", [Str(kind), f @ Fn(_)]) if &**kind == "click" => {
                let list = &mut self.elements.get_mut(&id).unwrap().listeners;
                if !list.iter().any(|a| a.eq(f, false)) {
                    if list.len() >= 16 {
                        return Err("Click listener limit".into());
                    }
                    list.push(f.clone());
                }
                Ok(Undefined)
            }
            (Console, "log", _) => {
                let mut line = String::new();
                for (i, v) in args.iter().enumerate() {
                    if i > 0 {
                        line.push(' ')
                    }
                    line.push_str(&v.string());
                    if line.len() >= 512 {
                        break;
                    }
                }
                self.log = line.chars().take(512).collect::<String>().into();
                Ok(Undefined)
            }
            (obj, _, _) => {
                let f = self.property(&obj, key)?;
                self.call_with(f, args, d + 1, obj)
            }
        }
    }
    fn eval(&mut self, p: &Rc<Program>, at: Id, s: usize, d: usize) -> Result<Value> {
        self.tick(d)?;
        match &p.code[at] {
            Node::Object(fields) => {
                let obj = self.record(None)?;
                for (k, expr) in fields {
                    let val = self.eval(p, *expr, s, d + 1)?;
                    self.set(obj.clone(), k, val)?;
                }
                Ok(obj)
            }
            Node::Array(expressions) => {
                let mut items = vec![];
                for expr in expressions {
                    items.push(self.eval(p, *expr, s, d + 1)?)
                }
                self.list(items)
            }
            Node::Index(obj, expr) => {
                let v = self.eval(p, *obj, s, d + 1)?;
                let key = self.eval(p, *expr, s, d + 1)?.string();
                self.property(&v, &key)
            }
            Node::Number(n) => Ok(Num(*n)),
            Node::String(x) => Ok(Str(x.clone())),
            Node::Name(k) => self.get(s, k),
            Node::Function(..) => Ok(Fn(Rc::new(Function {
                code: p.clone(),
                at,
                scope: s,
            }))),
            Node::Member(obj, key) => {
                let v = self.eval(p, *obj, s, d + 1)?;
                self.property(&v, key)
            }
            Node::Call(callee, exprs) => {
                let (target, method) = if let Node::Member(obj, key) = &p.code[*callee] {
                    (self.eval(p, *obj, s, d + 1)?, Some(key.clone()))
                } else if let Node::Index(obj, k) = &p.code[*callee] {
                    (
                        self.eval(p, *obj, s, d + 1)?,
                        Some(self.eval(p, *k, s, d + 1)?.string()),
                    )
                } else {
                    (self.eval(p, *callee, s, d + 1)?, None)
                };
                let mut args = vec![];
                for id in exprs {
                    args.push(self.eval(p, *id, s, d + 1)?)
                }
                if let Some(key) = method {
                    self.method(target, &key, &args, d + 1)
                } else {
                    self.invoke(target, &args, d + 1)
                }
            }
            Node::Unary(op, id) => {
                let v = self.eval(p, *id, s, d + 1)?;
                Ok(match *op {
                    "!" => Bool(!v.truth()),
                    "-" => Num(-v.number()),
                    _ => Num(v.number()),
                })
            }
            Node::Choose(test, yes, no) => {
                let passed = self.eval(p, *test, s, d + 1)?.truth();
                self.eval(p, if passed { *yes } else { *no }, s, d + 1)
            }
            Node::Binary(op, left, right) => {
                let a = self.eval(p, *left, s, d + 1)?;
                if *op == "&&" || *op == "||" {
                    return if a.truth() == (*op == "||") {
                        Ok(a)
                    } else {
                        self.eval(p, *right, s, d + 1)
                    };
                }
                binary(op, a, self.eval(p, *right, s, d + 1)?)
            }
            Node::Update(lhs, op, rhs) => {
                let (obj, key) = match &p.code[*lhs] {
                    Node::Name(k) => (None, k.clone()),
                    Node::Member(o, k) => (Some(self.eval(p, *o, s, d + 1)?), k.clone()),
                    Node::Index(o, k) => (
                        Some(self.eval(p, *o, s, d + 1)?),
                        self.eval(p, *k, s, d + 1)?.string(),
                    ),
                    _ => return Err("Bad assignment".into()),
                };
                let key = &key;
                let old = if *op == "=" {
                    Undefined
                } else if let Some(ref v) = obj {
                    self.property(v, key)?
                } else {
                    self.get(s, key)?
                };
                let val = if let Some(id) = rhs {
                    let r = self.eval(p, *id, s, d + 1)?;
                    if *op == "=" {
                        r
                    } else {
                        binary(&op[..1], old.clone(), r)?
                    }
                } else {
                    Num(old.number() + if *op == "++" { 1. } else { -1. })
                };
                if let Some(v) = obj {
                    self.set(v, key, val.clone())?
                } else {
                    let i = self
                        .find(s, key)
                        .ok_or_else(|| format!("Unknown name {key}"))?;
                    let slot = self.scopes[i].as_mut().unwrap().vars.get_mut(key).unwrap();
                    if slot.1 {
                        return Err(format!("Cannot assign to const {key}"));
                    }
                    slot.0 = val.clone();
                }
                if rhs.is_none() {
                    Ok(Num(old.number()))
                } else {
                    Ok(val)
                }
            }
            _ => Err("Expected expression".into()),
        }
    }
}

#[cfg(test)]
mod tests;
