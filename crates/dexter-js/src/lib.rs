//! Dexter's experimental, offline JavaScript subset. No filesystem, network,
//! native calls, dynamic code execution or ambient access to a browser host.
mod asyncfn;
mod builtins;
mod heap;
mod query;
mod regex;
mod regexp;
mod select;
mod syntax;
use heap::{Cell, Job};
use std::{
    collections::{BTreeMap, VecDeque},
    rc::Rc,
};
use syntax::{ClassInfo, FnInfo, Id, Key, Kind, Node, Pattern, Program, Prop};
type Result<T> = std::result::Result<T, String>;
type Text = Rc<str>;
const STRING_LIMIT: usize = 8192;
const MAX_ELEMENTS: usize = 256;
/// Objects in one document heap.
const HEAP_LIMIT: usize = 4096;
/// Live lexical scopes.
const SCOPE_LIMIT: usize = 2048;
/// Nested evaluation frames. Sized for a 1 MiB native thread stack.
const DEPTH_LIMIT: usize = 320;
/// Native stack bytes a task may use below its entry point. Debug builds
/// use larger frames, so the depth limit alone cannot bound the stack.
const STACK_BUDGET: usize = 512 * 1024;
/// Steps per script, event or timer task.
const FUEL: usize = 50_000;
/// Hidden key for the document's own listeners. Never a valid HTML id.
const DOCUMENT: &str = " document";
/// Event target name for the document itself, for hosts.
pub const DOCUMENT_TARGET: &str = DOCUMENT;

pub(crate) use builtins::number_text;

#[derive(Clone)]
enum Code {
    Function(Rc<FnInfo>),
    /// Field initializers of a class, run with `this` bound to the instance.
    Fields(Rc<ClassInfo>),
}
#[derive(Clone)]
struct Function {
    code: Rc<Program>,
    kind: Code,
    scope: usize,
    /// Object a method was defined on, for `super` lookups.
    home: Option<usize>,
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
    /// A function with a fixed receiver and leading arguments.
    Bound(Rc<(Value, Value, Vec<Value>)>),
    Document,
    Console,
    Builtin(&'static str),
    Event(usize),
    Ref(usize),
    Classes(Text),
    /// A getter and setter pair stored in an object field. Property reads
    /// and writes call them; script never sees this value directly.
    Accessor(Rc<(Value, Value)>),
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
            Str(s) => builtins::parse_number(s),
            _ => f64::NAN,
        }
    }
    fn nullish(&self) -> bool {
        matches!(self, Null | Undefined)
    }
    fn is_callable(&self) -> bool {
        matches!(self, Fn(_) | Bound(_) | Builtin(_))
    }
    fn eq(&self, other: &Self, loose: bool) -> bool {
        match (self, other) {
            (Null, Null) | (Undefined, Undefined) | (Console, Console) | (Document, Document) => {
                true
            }
            (Undefined, Null) | (Null, Undefined) => loose,
            (Num(a), Num(b)) => a == b,
            (Bool(a), Bool(b)) => a == b,
            (Str(a), Str(b)) | (Element(a), Element(b)) | (Classes(a), Classes(b)) => a == b,
            (Ref(a), Ref(b)) | (Event(a), Event(b)) => a == b,
            (Fn(a), Fn(b)) => Rc::ptr_eq(a, b),
            (Bound(a), Bound(b)) => Rc::ptr_eq(a, b),
            (Builtin(a), Builtin(b)) => a == b,
            (Str(_) | Num(_) | Bool(_), Str(_) | Num(_) | Bool(_)) if loose => {
                self.number() == other.number()
            }
            _ => false,
        }
    }
}
fn int32(v: f64) -> i32 {
    if !v.is_finite() {
        return 0;
    }
    (v.trunc().rem_euclid(4294967296.0) as u64 as u32) as i32
}

/// Completion of a statement.
enum Flow {
    Normal,
    Return(Value),
    Break(Option<Text>),
    Continue(Option<Text>),
}

#[derive(Default, Clone)]
struct Scope {
    parent: Option<usize>,
    /// Function or script scope, the target of `var`.
    func: bool,
    vars: BTreeMap<Text, (Value, bool)>,
}
#[derive(Clone)]
struct Listener {
    kind: Text,
    f: Value,
    capture: bool,
    once: bool,
}
#[derive(Clone)]
struct ElementData {
    parent: Option<Text>,
    /// The registered parent is the element's DOM parent.
    direct: bool,
    /// Lowercase HTML tag name; empty when the host did not supply one.
    tag: Text,
    /// Attributes other than class, as the host supplied them.
    attrs: Rc<[(Text, Text)]>,
    text: Option<Text>,
    class: Text,
    /// `on<type>` properties.
    handlers: BTreeMap<Text, Value>,
    listeners: Vec<Listener>,
}
#[derive(Clone)]
struct EventState {
    kind: Text,
    target: Text,
    current: Option<Text>,
    phase: u8,
    bubbles: bool,
    cancelable: bool,
    stopped: bool,
    immediate: bool,
    prevented: bool,
    key: Option<Text>,
}
/// Event properties supplied by the host.
#[derive(Clone, Copy, Debug)]
pub struct EventInit<'a> {
    /// Event type, such as `click`, `keydown` or `submit`.
    pub kind: &'a str,
    /// Whether the event bubbles to registered ancestors and the document.
    pub bubbles: bool,
    /// Whether preventDefault has an effect.
    pub cancelable: bool,
    /// KeyboardEvent.key for keyboard events.
    pub key: Option<&'a str>,
}
impl<'a> EventInit<'a> {
    /// A bubbling, cancelable event of this type.
    pub fn new(kind: &'a str) -> Self {
        Self {
            kind,
            bubbles: true,
            cancelable: true,
            key: None,
        }
    }
}
/// An element the host registers for scripts. See Runtime::register_element.
#[derive(Clone, Copy, Debug)]
pub struct ElementInit<'a> {
    /// The element's id, or a host key starting with a space.
    pub key: &'a str,
    /// HTML tag name.
    pub tag: &'a str,
    /// Attributes, including id when present.
    pub attrs: &'a [(&'a str, &'a str)],
    /// The class attribute, which scripts may change.
    pub class: &'a str,
    /// Text of a plain text leaf.
    pub text: Option<&'a str>,
    /// Key of the nearest registered ancestor.
    pub parent: Option<&'a str>,
    /// Whether that ancestor is the element's DOM parent.
    pub direct: bool,
}
/// Most elements a document may register.
pub const ELEMENT_LIMIT: usize = MAX_ELEMENTS;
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
    callback: Value,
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
    events: Vec<EventState>,
    /// Value of the active `throw`, if the pending error came from script.
    thrown: Option<Value>,
    /// Prototype objects for built-in error constructors.
    protos: BTreeMap<&'static str, usize>,
    seed: u64,
    /// Address of a local in the current task's entry frame.
    stack_base: usize,
    /// Registered element keys in document order.
    order: Vec<Text>,
    /// Async calls parked at an await, by continuation number.
    conts: BTreeMap<u32, asyncfn::Cont>,
    next_cont: u32,
    /// Companion records holding the named properties of arrays.
    extras: BTreeMap<usize, usize>,
    /// Depth of the most recent evaluation step, for accessor calls.
    depth: usize,
}
impl Default for Runtime {
    fn default() -> Self {
        let mut elements = BTreeMap::new();
        elements.insert(
            DOCUMENT.into(),
            ElementData {
                parent: None,
                direct: false,
                tag: "".into(),
                attrs: Rc::new([]),
                text: None,
                class: "".into(),
                handlers: BTreeMap::new(),
                listeners: vec![],
            },
        );
        Self {
            heap: vec![],
            jobs: VecDeque::new(),
            scopes: vec![Some(Scope {
                func: true,
                ..Scope::default()
            })],
            elements,
            dirty: BTreeMap::new(),
            fuel: 0,
            log: "".into(),
            bytes: 0,
            now: 0,
            next_id: 0,
            timers: BTreeMap::new(),
            events: vec![],
            thrown: None,
            protos: BTreeMap::new(),
            seed: 0x9E37_79B9_7F4A_7C15,
            stack_base: 0,
            extras: BTreeMap::new(),
            depth: 0,
            order: vec![],
            conts: BTreeMap::new(),
            next_cont: 0,
        }
    }
}
/// Budget and size errors end the task. Script cannot catch them.
fn fatal(e: &str) -> bool {
    e.contains("limit") || e.contains("Limit")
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
            rt.invoke(callback, &[], 0)?;
            Ok(())
        });
        if result.is_err() {
            self.collect()
        }
        result.map(|_| true)
    }
    /// Register a named element. Only a plain text leaf receives a text slot.
    pub fn register(&mut self, id: &str, text: Option<&str>, class: &str) -> Result<()> {
        self.register_child(id, text, class, None)
    }
    /// Register a named element below its nearest registered ancestor.
    /// Events bubble along these links, then to the document.
    pub fn register_child(
        &mut self,
        id: &str,
        text: Option<&str>,
        class: &str,
        parent: Option<&str>,
    ) -> Result<()> {
        if id.starts_with(' ') {
            return Err("Duplicate element ID".into());
        }
        self.register_element(ElementInit {
            key: id,
            tag: "",
            attrs: &[("id", id)],
            class,
            text,
            parent,
            direct: false,
        })
    }
    /// Register an element with its tag and attributes so selectors can
    /// find it. A key starting with a space names an element without an
    /// id; getElementById never returns it.
    pub fn register_element(&mut self, init: ElementInit<'_>) -> Result<()> {
        let ElementInit {
            key: id,
            tag,
            attrs,
            class,
            text,
            parent,
            direct,
        } = init;
        if attrs.len() > 16
            || tag.len() > 64
            || attrs
                .iter()
                .any(|(k, v)| k.len() > 64 || v.len() > STRING_LIMIT)
        {
            return Err("Local DOM size limit".into());
        }
        if self.elements.len() > MAX_ELEMENTS
            || id.is_empty()
            || id.len() > 128
            || class.len() > STRING_LIMIT
            || text.is_some_and(|t| t.len() > STRING_LIMIT)
        {
            return Err("Local DOM size limit".into());
        }
        if self.elements.contains_key(id) || id == DOCUMENT {
            return Err("Duplicate element ID".into());
        }
        let parent = match parent {
            Some(p) => Some(
                self.elements
                    .get_key_value(p)
                    .ok_or("Register parents first")?
                    .0
                    .clone(),
            ),
            None => None,
        };
        self.order.push(id.into());
        self.elements.insert(
            id.into(),
            ElementData {
                parent,
                direct,
                tag: tag.to_ascii_lowercase().into(),
                attrs: attrs
                    .iter()
                    .filter(|(k, _)| *k != "class")
                    .map(|(k, v)| (Text::from(*k), Text::from(*v)))
                    .collect(),
                text: text.map(Into::into),
                class: class.into(),
                handlers: BTreeMap::new(),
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
            rt.hoist(&p, p.root, 0)?;
            match rt.exec(&p, p.root, 0, 0)? {
                Flow::Normal => Ok(()),
                _ => Err("Illegal break or continue".into()),
            }
        })
    }
    /// Dispatch a click on an element and its registered ancestors.
    pub fn click(&mut self, id: &str) -> Result<()> {
        self.dispatch(id, EventInit::new("click")).map(|_| ())
    }
    /// Dispatch one event through capture, target and bubble phases in a
    /// fresh task. Returns true when a listener called preventDefault.
    pub fn dispatch(&mut self, target: &str, init: EventInit<'_>) -> Result<bool> {
        if init.kind.is_empty() || init.kind.len() > 64 {
            return Err("Invalid event type".into());
        }
        let mut prevented = false;
        self.task(|rt| {
            prevented = rt.fire_event(target, init, 0)?;
            Ok(())
        })?;
        Ok(prevented)
    }
    /// Whether a DOM node has a direct click handler.
    pub fn listens(&self, id: &str) -> bool {
        self.listens_for(id, "click")
    }
    /// Whether the element or document has a listener for this event type.
    pub fn listens_for(&self, id: &str, kind: &str) -> bool {
        self.elements.get(id).is_some_and(|e| {
            e.handlers.contains_key(kind) || e.listeners.iter().any(|l| &*l.kind == kind)
        })
    }
    /// Whether any element on the path from this one to the document listens.
    pub fn reaches(&self, id: &str, kind: &str) -> bool {
        self.path(id).iter().any(|k| self.listens_for(k, kind))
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
        next.events.clear();
        next.thrown = None;
        next.fuel = FUEL;
        let marker = 0u8;
        next.stack_base = std::hint::black_box(&marker) as *const u8 as usize;
        if let Err(e) = f(&mut next).and_then(|_| next.drain()) {
            return Err(match next.thrown.take() {
                Some(v) if !fatal(&e) => format!("Uncaught {}", next.describe(&v)),
                _ => e,
            });
        }
        next.events.clear();
        next.collect();
        *self = next;
        Ok(())
    }
    fn path(&self, id: &str) -> Vec<Text> {
        let mut out = vec![];
        let mut cur = self.elements.get_key_value(id).map(|(k, _)| k.clone());
        while let Some(k) = cur {
            if out.len() > MAX_ELEMENTS {
                break;
            }
            cur = self.elements[&k].parent.clone();
            out.push(k);
        }
        if out.last().is_none_or(|k| &**k != DOCUMENT) {
            out.push(DOCUMENT.into());
        }
        out
    }
    fn fire_event(&mut self, target: &str, init: EventInit<'_>, d: usize) -> Result<bool> {
        if !self.elements.contains_key(target) {
            return Err("Missing target".into());
        }
        if self.events.len() >= 64 {
            return Err("Nested event limit".into());
        }
        let path = self.path(target);
        let ev = self.events.len();
        self.events.push(EventState {
            kind: init.kind.into(),
            target: path[0].clone(),
            current: None,
            phase: 0,
            bubbles: init.bubbles,
            cancelable: init.cancelable,
            stopped: false,
            immediate: false,
            prevented: false,
            key: init.key.map(Into::into),
        });
        // Capture from the document down, then target, then bubble up.
        let mut order: Vec<(Text, u8)> = path[1..].iter().rev().map(|k| (k.clone(), 1)).collect();
        order.push((path[0].clone(), 2));
        if init.bubbles {
            order.extend(path[1..].iter().map(|k| (k.clone(), 3)));
        }
        for (key, phase) in order {
            if self.events[ev].stopped {
                break;
            }
            let el = &self.elements[&key];
            let mut calls: Vec<(Value, Option<usize>)> = vec![];
            for (i, l) in el.listeners.iter().enumerate() {
                if *l.kind == *init.kind && (phase == 2 || (phase == 1) == l.capture) {
                    calls.push((l.f.clone(), l.once.then_some(i)));
                }
            }
            if phase != 1
                && let Some(h) = el.handlers.get(init.kind)
            {
                calls.push((h.clone(), None));
            }
            if calls.is_empty() {
                continue;
            }
            {
                let e = &mut self.events[ev];
                e.current = Some(key.clone());
                e.phase = phase;
            }
            let receiver = if &*key == DOCUMENT {
                Document
            } else {
                Element(key.clone())
            };
            let mut removed = 0;
            for (f, once) in calls {
                if let Some(i) = once {
                    // Remove before calling, as the DOM does.
                    let list = &mut self.elements.get_mut(&key).unwrap().listeners;
                    if let Some(pos) = list
                        .iter()
                        .position(|l| l.f.eq(&f, false) && l.once && i >= removed)
                    {
                        list.remove(pos);
                        removed += 1;
                    }
                }
                self.call_with(f, &[Event(ev)], d + 1, receiver.clone())?;
                if self.events[ev].immediate {
                    break;
                }
            }
        }
        let e = &mut self.events[ev];
        e.current = None;
        e.phase = 0;
        Ok(e.prevented && e.cancelable)
    }
    fn scope(&mut self, parent: usize, func: bool) -> Result<usize> {
        let slot = self
            .scopes
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.scopes.len());
        if slot >= SCOPE_LIMIT {
            return Err("Scope limit".into());
        }
        let scope = Some(Scope {
            parent: Some(parent),
            func,
            vars: BTreeMap::new(),
        });
        if slot == self.scopes.len() {
            self.scopes.push(scope)
        } else {
            self.scopes[slot] = scope
        }
        Ok(slot)
    }
    // A scope with no closure inside can be released when control leaves it.
    fn release(&mut self, slot: usize, from: usize) {
        if slot != from && slot != 0 {
            self.scopes[slot] = None
        }
    }
    fn tick(&mut self, d: usize) -> Result<()> {
        let marker = 0u8;
        let here = std::hint::black_box(&marker) as *const u8 as usize;
        if d > DEPTH_LIMIT
            || (self.stack_base != 0 && self.stack_base.abs_diff(here) > STACK_BUDGET)
        {
            return Err("Evaluation depth limit".into());
        }
        self.fuel = self.fuel.checked_sub(1).ok_or("Execution step limit")?;
        self.depth = d;
        Ok(())
    }
    /// Store a getter or setter, keeping the other half of an existing pair.
    fn define_accessor(&mut self, id: usize, key: &str, f: Value, setter: bool) -> Result<()> {
        if key.starts_with('\0') {
            return Err("Invalid property name".into());
        }
        let (get, set) = match self.own_get(id, key)? {
            Accessor(pair) => (pair.0.clone(), pair.1.clone()),
            _ => (Undefined, Undefined),
        };
        let pair = if setter { (get, f) } else { (f, set) };
        self.assign(id, key, Accessor(Rc::new(pair)))
    }
    /// The accessor pair a write to this key reaches, if any.
    fn find_accessor(&self, id: usize, key: &str) -> Result<Option<Rc<(Value, Value)>>> {
        if !matches!(self.cell(id), Cell::Record { .. }) {
            return Ok(None);
        }
        Ok(match self.lookup(id, key)? {
            Accessor(pair) => Some(pair),
            _ => None,
        })
    }
    fn spend(&mut self, n: usize) -> Result<()> {
        self.fuel = self.fuel.checked_sub(n).ok_or("Execution step limit")?;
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
            "NaN" => Num(f64::NAN),
            "Infinity" => Num(f64::INFINITY),
            "document" => Document,
            "console" => Console,
            "this" => Undefined,
            _ => builtins::global(key)
                .ok_or_else(|| format!("ReferenceError: {key} is not defined"))?,
        })
    }
    /// Throw a new error object of a built-in type.
    fn throw<T>(&mut self, kind: &'static str, msg: &str) -> Result<T> {
        let e = self.make_error(kind, msg)?;
        self.thrown = Some(e);
        Err(format!("{kind}: {msg}"))
    }
    fn declare(&mut self, s: usize, key: &Text, v: Value, kind: Kind) -> Result<()> {
        let mut target = s;
        if kind == Kind::Var {
            while let Some(scope) = self.scopes[target].as_ref() {
                if scope.func {
                    break;
                }
                target = scope.parent.ok_or("Missing function scope")?;
            }
        }
        let vars = &mut self.scopes[target].as_mut().unwrap().vars;
        if vars.len() >= 256 {
            return Err("Variable limit".into());
        }
        match vars.get_mut(key) {
            Some(slot) if kind == Kind::Var && !slot.1 => {
                if !matches!(v, Undefined) {
                    slot.0 = v
                }
            }
            Some(_) => {
                return self.throw(
                    "SyntaxError",
                    &format!("Identifier '{key}' has already been declared"),
                );
            }
            None => {
                vars.insert(key.clone(), (v, kind == Kind::Const));
            }
        }
        Ok(())
    }
    // Function declarations are visible throughout their block.
    fn hoist(&mut self, p: &Rc<Program>, block: Id, s: usize) -> Result<()> {
        let Node::Block(body) = &p.code[block] else {
            return Ok(());
        };
        for id in body {
            match &p.code[*id] {
                Node::FunctionDecl(name, f) => {
                    let v = self.closure(p, *f, s, None);
                    let vars = &mut self.scopes[s].as_mut().unwrap().vars;
                    if vars.len() >= 256 {
                        return Err("Variable limit".into());
                    }
                    vars.insert(name.clone(), (v, false));
                }
                Node::Declare(Kind::Var, list) => {
                    for (pat, _) in list {
                        if let Pattern::Name(n) = pat
                            && self.find(s, n).is_none()
                        {
                            self.declare(s, n, Undefined, Kind::Var)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn closure(&self, p: &Rc<Program>, at: Id, s: usize, home: Option<usize>) -> Value {
        let Node::Function(info) = &p.code[at] else {
            unreachable!()
        };
        Fn(Rc::new(Function {
            code: p.clone(),
            kind: Code::Function(info.clone()),
            scope: s,
            home,
        }))
    }
    fn block_needs_scope(p: &Program, body: &[Id]) -> bool {
        body.iter().any(|i| {
            matches!(
                p.code[*i],
                Node::Declare(Kind::Let | Kind::Const, _)
                    | Node::FunctionDecl(..)
                    | Node::ClassDecl(..)
            )
        })
    }
    fn exec(&mut self, p: &Rc<Program>, at: Id, s: usize, d: usize) -> Result<Flow> {
        self.tick(d)?;
        match &p.code[at] {
            Node::Block(body) => {
                let frame = if at != p.root && Self::block_needs_scope(p, body) {
                    let f = self.scope(s, false)?;
                    self.hoist(p, at, f)?;
                    f
                } else {
                    if at != p.root {
                        self.hoist(p, at, s)?;
                    }
                    s
                };
                let mut out = Flow::Normal;
                for id in body {
                    out = self.exec(p, *id, frame, d + 1)?;
                    if !matches!(out, Flow::Normal) {
                        break;
                    }
                }
                if frame != s && !p.captures[at] {
                    self.release(frame, s);
                }
                return Ok(out);
            }
            Node::Declare(kind, list) => {
                for (pat, rhs) in list {
                    let v = if let Some(id) = rhs {
                        self.eval(p, *id, s, d + 1)?
                    } else if *kind == Kind::Var {
                        // `var x;` keeps an existing value.
                        if let Pattern::Name(n) = pat
                            && self.find(s, n).is_some()
                        {
                            continue;
                        }
                        Undefined
                    } else {
                        Undefined
                    };
                    if let (Pattern::Name(n), Value::Fn(_), Some(id)) = (pat, &v, rhs) {
                        let _ = (n, id);
                    }
                    self.bind(p, pat, v, s, Some(*kind), d + 1)?;
                }
            }
            Node::FunctionDecl(..) => {}
            Node::ClassDecl(name, c) => {
                let v = self.eval(p, *c, s, d + 1)?;
                self.declare(s, name, v, Kind::Let)?;
            }
            Node::Return(rhs) => {
                return Ok(Flow::Return(if let Some(id) = rhs {
                    self.eval(p, *id, s, d + 1)?
                } else {
                    Undefined
                }));
            }
            Node::Break(l) => return Ok(Flow::Break(l.clone())),
            Node::Continue(l) => return Ok(Flow::Continue(l.clone())),
            Node::Throw(e) => {
                let v = self.eval(p, *e, s, d + 1)?;
                let text = format!("Uncaught {}", self.describe(&v));
                self.thrown = Some(v);
                return Err(text);
            }
            Node::Labeled(label, body) => {
                return Ok(match self.exec_labeled(p, *body, s, d + 1, Some(label))? {
                    Flow::Break(Some(l)) if l == *label => Flow::Normal,
                    other => other,
                });
            }
            Node::Try(body, catch, finally) => {
                let mut result = self.exec(p, *body, s, d + 1);
                if let (Err(e), Some((binding, handler))) = (&result, catch)
                    && !fatal(e)
                {
                    let e = e.clone();
                    let value = match self.thrown.take() {
                        Some(v) => v,
                        None => self.internal_error(&e)?,
                    };
                    let frame = self.scope(s, false)?;
                    if let Some(pat) = binding {
                        self.bind(p, pat, value, frame, Some(Kind::Let), d + 1)?;
                    }
                    result = self.exec(p, *handler, frame, d + 1);
                }
                if let Some(f) = finally {
                    if let Err(e) = &result
                        && fatal(e)
                    {
                        return result;
                    }
                    let saved = self.thrown.take();
                    match self.exec(p, *f, s, d + 1)? {
                        Flow::Normal => self.thrown = saved,
                        other => return Ok(other),
                    }
                }
                return result;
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
            Node::Switch(test, cases) => {
                let v = self.eval(p, *test, s, d + 1)?;
                let frame = self.scope(s, false)?;
                let mut start = None;
                for (i, (t, _)) in cases.iter().enumerate() {
                    if let Some(t) = t
                        && self.eval(p, *t, frame, d + 1)?.eq(&v, false)
                    {
                        start = Some(i);
                        break;
                    }
                }
                let start = start.or_else(|| cases.iter().position(|(t, _)| t.is_none()));
                if let Some(start) = start {
                    for (_, body) in &cases[start..] {
                        for id in body {
                            match self.exec(p, *id, frame, d + 1)? {
                                Flow::Normal => {}
                                Flow::Break(None) => return Ok(Flow::Normal),
                                other => return Ok(other),
                            }
                        }
                    }
                }
            }
            Node::For(..) | Node::While(..) | Node::DoWhile(..) | Node::ForEach(..) => {
                return self.exec_labeled(p, at, s, d, None);
            }
            _ => return Err("Expected statement".into()),
        }
        Ok(Flow::Normal)
    }
    // Run a loop body. Returns Some(flow) when the loop must stop.
    fn body(
        &mut self,
        p: &Rc<Program>,
        body: Id,
        s: usize,
        d: usize,
        label: Option<&Text>,
    ) -> Result<Option<Flow>> {
        Ok(match self.exec(p, body, s, d + 1)? {
            Flow::Normal | Flow::Continue(None) => None,
            Flow::Continue(Some(l)) if Some(&l) == label => None,
            Flow::Break(None) => Some(Flow::Normal),
            Flow::Break(Some(l)) if Some(&l) == label => Some(Flow::Normal),
            other => Some(other),
        })
    }
    fn exec_labeled(
        &mut self,
        p: &Rc<Program>,
        at: Id,
        s: usize,
        d: usize,
        label: Option<&Text>,
    ) -> Result<Flow> {
        match &p.code[at] {
            Node::For(init, test, step, body) => {
                let scoped = matches!(p.code[*init], Node::Declare(Kind::Let | Kind::Const, _));
                let mut env = if scoped { self.scope(s, false)? } else { s };
                let capture = p.captures[at];
                self.exec(p, *init, env, d + 1)?;
                loop {
                    self.tick(d)?;
                    if let Some(test) = test
                        && !self.eval(p, *test, env, d + 1)?.truth()
                    {
                        break;
                    }
                    if let Some(flow) = self.body(p, *body, env, d, label)? {
                        return Ok(flow);
                    }
                    if scoped {
                        let next = self.scope(s, false)?;
                        self.scopes[next] = self.scopes[env].clone();
                        if !capture {
                            self.release(env, s);
                        }
                        env = next;
                    }
                    if let Some(step) = step {
                        self.eval(p, *step, env, d + 1)?;
                    }
                }
                if scoped && !capture {
                    self.release(env, s);
                }
            }
            Node::While(test, body) => {
                while self.eval(p, *test, s, d + 1)?.truth() {
                    self.tick(d)?;
                    if let Some(flow) = self.body(p, *body, s, d, label)? {
                        return Ok(flow);
                    }
                }
            }
            Node::DoWhile(body, test) => loop {
                self.tick(d)?;
                if let Some(flow) = self.body(p, *body, s, d, label)? {
                    return Ok(flow);
                }
                if !self.eval(p, *test, s, d + 1)?.truth() {
                    break;
                }
            },
            Node::ForEach(kind, pat, object, body, of) => {
                let obj = self.eval(p, *object, s, d + 1)?;
                let items = if *of {
                    self.iterate(&obj)?
                } else {
                    match &obj {
                        Ref(id) => {
                            let keys = self.enumerable(*id)?;
                            keys.into_iter().map(Str).collect()
                        }
                        Str(t) => (0..t.encode_utf16().count())
                            .map(|i| Str(i.to_string().into()))
                            .collect(),
                        _ => vec![],
                    }
                };
                let capture = p.captures[at];
                for item in items {
                    self.tick(d)?;
                    let env = if kind.is_some() {
                        self.scope(s, false)?
                    } else {
                        s
                    };
                    self.bind(p, pat, item, env, *kind, d + 1)?;
                    let flow = self.body(p, *body, env, d, label)?;
                    if env != s && !capture {
                        self.release(env, s);
                    }
                    if let Some(flow) = flow {
                        return Ok(flow);
                    }
                }
            }
            _ => return self.exec(p, at, s, d),
        }
        Ok(Flow::Normal)
    }
    /// Values produced by for-of and spread.
    fn iterate(&mut self, v: &Value) -> Result<Vec<Value>> {
        Ok(match v {
            Str(s) => s.chars().map(|c| Str(c.to_string().into())).collect(),
            Ref(id) => match self.cell(*id) {
                Cell::List(items) => items.clone(),
                Cell::Map { set: true, entries } => {
                    entries.iter().map(|(k, _)| k.clone()).collect()
                }
                Cell::Map { entries, .. } => {
                    let pairs: Vec<_> = entries.clone();
                    let mut out = vec![];
                    for (k, v) in pairs {
                        out.push(self.list(vec![k, v])?);
                    }
                    out
                }
                _ => return self.throw("TypeError", "object is not iterable"),
            },
            _ => {
                return self.throw(
                    "TypeError",
                    &format!("{} is not iterable", self.describe(v)),
                );
            }
        })
    }
    /// Bind a pattern to a value. With no kind, assign to existing bindings.
    fn bind(
        &mut self,
        p: &Rc<Program>,
        pat: &Pattern,
        v: Value,
        s: usize,
        kind: Option<Kind>,
        d: usize,
    ) -> Result<()> {
        self.tick(d)?;
        match pat {
            Pattern::Name(n) => match kind {
                Some(k) => self.declare(s, n, v, k),
                None => self.assign_name(s, n, v),
            },
            Pattern::Target(id) => {
                let (obj, key) = match &p.code[*id] {
                    Node::Member(o, k, _) => (self.eval(p, *o, s, d + 1)?, k.clone()),
                    Node::Index(o, k, _) => {
                        let o = self.eval(p, *o, s, d + 1)?;
                        let k = self.eval(p, *k, s, d + 1)?;
                        (o, self.key_text(&k)?)
                    }
                    _ => return Err("Invalid assignment target".into()),
                };
                self.set(obj, &key, v)
            }
            Pattern::Array(items, rest) => {
                if v.nullish() {
                    return self.throw(
                        "TypeError",
                        &format!("{} is not iterable", self.describe(&v)),
                    );
                }
                let values = self.iterate(&v)?;
                for (i, item) in items.iter().enumerate() {
                    if let Some((pat, default)) = item {
                        let mut x = values.get(i).cloned().unwrap_or(Undefined);
                        if matches!(x, Undefined)
                            && let Some(dflt) = default
                        {
                            x = self.eval(p, *dflt, s, d + 1)?;
                        }
                        self.bind(p, pat, x, s, kind, d + 1)?;
                    }
                }
                if let Some(rest) = rest {
                    let tail = values.get(items.len()..).unwrap_or(&[]).to_vec();
                    let list = self.list(tail)?;
                    self.bind(p, rest, list, s, kind, d + 1)?;
                }
                Ok(())
            }
            Pattern::Object(fields, rest) => {
                if v.nullish() {
                    return self.throw(
                        "TypeError",
                        &format!(
                            "Cannot destructure '{}' as it is {}.",
                            self.describe(&v),
                            self.describe(&v)
                        ),
                    );
                }
                let mut used = vec![];
                for (key, pat, default) in fields {
                    let k = match key {
                        Key::Name(n) => n.clone(),
                        Key::Computed(e) => {
                            let k = self.eval(p, *e, s, d + 1)?;
                            self.key_text(&k)?
                        }
                    };
                    let mut x = self.property(&v, &k)?;
                    if matches!(x, Undefined)
                        && let Some(dflt) = default
                    {
                        x = self.eval(p, *dflt, s, d + 1)?;
                    }
                    used.push(k);
                    self.bind(p, pat, x, s, kind, d + 1)?;
                }
                if let Some(rest) = rest {
                    let obj = self.record(None)?;
                    if let Ref(id) = v {
                        for k in self.enumerable(id)? {
                            if !used.contains(&k) {
                                let x = self.lookup(id, &k)?;
                                self.set(obj.clone(), &k, x)?;
                            }
                        }
                    }
                    self.bind(p, rest, obj, s, kind, d + 1)?;
                }
                Ok(())
            }
        }
    }
    fn assign_name(&mut self, s: usize, key: &str, val: Value) -> Result<()> {
        let Some(i) = self.find(s, key) else {
            return self.throw("ReferenceError", &format!("{key} is not defined"));
        };
        let slot = self.scopes[i].as_mut().unwrap().vars.get_mut(key).unwrap();
        if slot.1 {
            return self.throw("TypeError", "Assignment to constant variable.");
        }
        slot.0 = val;
        Ok(())
    }
    fn invoke(&mut self, f: Value, args: &[Value], d: usize) -> Result<Value> {
        self.call_with(f, args, d, Undefined)
    }
    fn call_with(&mut self, f: Value, args: &[Value], d: usize, receiver: Value) -> Result<Value> {
        self.tick(d)?;
        match f {
            Builtin(name) => return self.call_builtin(name, args, d, receiver),
            Bound(b) => {
                let (f, this, pre) = &*b;
                let mut all = pre.clone();
                all.extend_from_slice(args);
                return self.call_with(f.clone(), &all, d + 1, this.clone());
            }
            Fn(_) => {}
            Ref(id) if self.is_class(id) => {
                return self.throw(
                    "TypeError",
                    "Class constructor cannot be invoked without 'new'",
                );
            }
            other => {
                return self.throw(
                    "TypeError",
                    &format!("{} is not a function", self.describe(&other)),
                );
            }
        }
        let Fn(f) = f else { unreachable!() };
        let info = match &f.kind {
            Code::Function(info) => info.clone(),
            Code::Fields(_) => return Err("Invalid call".into()),
        };
        let frame = self.scope(f.scope, !info.arrow)?;
        {
            let vars = &mut self.scopes[frame].as_mut().unwrap().vars;
            if !info.arrow {
                vars.insert("this".into(), (receiver, true));
                if let Some(home) = f.home {
                    vars.insert("\0home".into(), (Ref(home), true));
                }
            }
        }
        let code = &f.code;
        for (i, (pat, default)) in info.params.iter().enumerate() {
            let mut v = args.get(i).cloned().unwrap_or(Undefined);
            if matches!(v, Undefined)
                && let Some(dflt) = default
            {
                v = self.eval(code, *dflt, frame, d + 1)?;
            }
            self.bind(code, pat, v, frame, Some(Kind::Let), d + 1)?;
        }
        if let Some(rest) = &info.rest {
            let tail = args.get(info.params.len()..).unwrap_or(&[]).to_vec();
            let list = self.list(tail)?;
            self.bind(code, rest, list, frame, Some(Kind::Let), d + 1)?;
        }
        if info.is_async {
            return self.start_async(code.clone(), &info, frame, d + 1);
        }
        let out = if info.inline {
            self.eval(code, info.body, frame, d + 1)?
        } else {
            self.hoist(code, info.body, frame)?;
            match self.exec_body(code, info.body, frame, d + 1)? {
                Flow::Return(v) => v,
                Flow::Normal => Undefined,
                _ => return Err("Illegal break or continue".into()),
            }
        };
        if !info.captures {
            self.release(frame, f.scope);
        }
        Ok(out)
    }
    // Run a function body in its parameter frame without a second scope.
    fn exec_body(&mut self, p: &Rc<Program>, at: Id, s: usize, d: usize) -> Result<Flow> {
        let Node::Block(body) = &p.code[at] else {
            return self.exec(p, at, s, d);
        };
        for id in body {
            let out = self.exec(p, *id, s, d + 1)?;
            if !matches!(out, Flow::Normal) {
                return Ok(out);
            }
        }
        Ok(Flow::Normal)
    }
    fn is_class(&self, id: usize) -> bool {
        matches!(self.cell(id), Cell::Record { fields, .. } if fields.iter().any(|(k, _)| &**k == "\0class"))
    }
    /// Create an instance of a class or a supported built-in.
    fn construct(&mut self, ctor: Value, args: &[Value], d: usize) -> Result<Value> {
        self.tick(d)?;
        match ctor {
            Builtin(name) => self.construct_builtin(name, args, d),
            Ref(id) if self.is_class(id) => {
                let proto = match self.lookup(id, "prototype")? {
                    Ref(p) => Some(p),
                    _ => None,
                };
                let obj = self.record(proto)?;
                self.init_instance(id, obj.clone(), args, d + 1)?;
                Ok(obj)
            }
            other => self.throw(
                "TypeError",
                &format!("{} is not a constructor", self.describe(&other)),
            ),
        }
    }
    // Run the constructor chain of class `id` on an existing object.
    fn init_instance(&mut self, id: usize, obj: Value, args: &[Value], d: usize) -> Result<()> {
        self.tick(d)?;
        let ctor = self.own_get(id, "\0ctor")?;
        let parent = self.own_get(id, "\0parent")?;
        if ctor.is_callable() {
            if parent.nullish() {
                self.init_fields(id, &obj, d + 1)?;
            }
            let r = self.call_with(ctor, args, d + 1, obj.clone())?;
            let _ = r;
        } else {
            if !parent.nullish() {
                self.super_call(&parent, obj.clone(), args, d + 1)?;
            }
            self.init_fields(id, &obj, d + 1)?;
        }
        Ok(())
    }
    fn super_call(&mut self, parent: &Value, obj: Value, args: &[Value], d: usize) -> Result<()> {
        match parent {
            Ref(pid) if self.is_class(*pid) => self.init_instance(*pid, obj, args, d + 1),
            Builtin(name) if builtins::is_error(name) => {
                if let Some(msg) = args.first().filter(|m| !matches!(m, Undefined)) {
                    let m = Str(self.stringify(msg)?);
                    self.set(obj, "message", m)?;
                }
                Ok(())
            }
            Builtin("Object") => Ok(()),
            _ => self.throw("TypeError", "Unsupported base class"),
        }
    }
    fn init_fields(&mut self, id: usize, obj: &Value, d: usize) -> Result<()> {
        let init = self.own_get(id, "\0init")?;
        let Fn(f) = init else { return Ok(()) };
        let Code::Fields(info) = &f.kind else {
            return Ok(());
        };
        let frame = self.scope(f.scope, true)?;
        let vars = &mut self.scopes[frame].as_mut().unwrap().vars;
        vars.insert("this".into(), (obj.clone(), true));
        for (key, value, is_static) in &info.fields {
            if *is_static {
                continue;
            }
            let k = self.class_key(&f.code, key, frame, d)?;
            let v = match value {
                Some(e) => self.eval(&f.code, *e, frame, d + 1)?,
                None => Undefined,
            };
            self.set(obj.clone(), &k, v)?;
        }
        Ok(())
    }
    fn class_key(&mut self, p: &Rc<Program>, key: &Key, s: usize, d: usize) -> Result<Text> {
        Ok(match key {
            Key::Name(n) => n.clone(),
            Key::Computed(e) => {
                let k = self.eval(p, *e, s, d + 1)?;
                self.key_text(&k)?
            }
        })
    }
    fn make_class(
        &mut self,
        p: &Rc<Program>,
        at: Id,
        info: &Rc<ClassInfo>,
        s: usize,
        d: usize,
    ) -> Result<Value> {
        let parent = match info.parent {
            Some(e) => {
                let v = self.eval(p, e, s, d + 1)?;
                match &v {
                    Ref(id) if self.is_class(*id) => v,
                    Builtin(n) if builtins::is_error(n) || *n == "Object" => v,
                    Null => v,
                    _ => {
                        return self.throw("TypeError", "Class extends value is not a constructor");
                    }
                }
            }
            None => Undefined,
        };
        let parent_proto = match &parent {
            Ref(pid) => match self.lookup(*pid, "prototype")? {
                Ref(x) => Some(x),
                _ => None,
            },
            Builtin(n) if builtins::is_error(n) => Some(self.proto(n)?),
            _ => None,
        };
        let static_parent = match &parent {
            Ref(pid) => Some(*pid),
            _ => None,
        };
        let proto = self.record(parent_proto)?;
        let class = self.record(static_parent)?;
        let (Ref(pid), Ref(cid)) = (proto.clone(), class.clone()) else {
            unreachable!()
        };
        let scope = self.scope(s, false)?;
        if let Some(name) = &info.name {
            self.scopes[scope]
                .as_mut()
                .unwrap()
                .vars
                .insert(name.clone(), (class.clone(), true));
        }
        self.assign(cid, "\0class", Bool(true))?;
        self.assign(cid, "\0parent", parent)?;
        self.assign(cid, "prototype", proto.clone())?;
        self.assign(
            cid,
            "name",
            Str(info.name.clone().unwrap_or_else(|| "".into())),
        )?;
        self.assign(pid, "\0hidden-constructor", class.clone())?;
        if let Some(c) = info.ctor {
            let f = self.closure(p, c, scope, Some(pid));
            self.assign(cid, "\0ctor", f)?;
        }
        self.assign(
            cid,
            "\0init",
            Fn(Rc::new(Function {
                code: p.clone(),
                kind: Code::Fields(info.clone()),
                scope,
                home: Some(pid),
            })),
        )?;
        for (key, f, is_static) in &info.methods {
            let k = self.class_key(p, key, scope, d)?;
            let home = if *is_static { cid } else { pid };
            let m = self.closure(p, *f, scope, Some(home));
            self.assign(home, &k, m)?;
        }
        for (key, f, is_static, setter) in &info.accessors {
            let k = self.class_key(p, key, scope, d)?;
            let home = if *is_static { cid } else { pid };
            let m = self.closure(p, *f, scope, Some(home));
            self.define_accessor(home, &k, m, *setter)?;
        }
        for (key, value, is_static) in &info.fields {
            if !*is_static {
                continue;
            }
            let k = self.class_key(p, key, scope, d)?;
            let frame = self.scope(scope, true)?;
            self.scopes[frame]
                .as_mut()
                .unwrap()
                .vars
                .insert("this".into(), (class.clone(), true));
            let v = match value {
                Some(e) => self.eval(p, *e, frame, d + 1)?,
                None => Undefined,
            };
            self.assign(cid, &k, v)?;
        }
        let _ = at;
        Ok(class)
    }
    /// Prototype object shared by built-in error instances.
    fn proto(&mut self, name: &'static str) -> Result<usize> {
        if let Some(id) = self.protos.get(name) {
            return Ok(*id);
        }
        let parent = if name == "Error" {
            None
        } else {
            Some(self.proto("Error")?)
        };
        let Ref(id) = self.record(parent)? else {
            unreachable!()
        };
        self.assign(id, "\0error", Bool(true))?;
        self.assign(id, "name", Str(name.into()))?;
        self.assign(id, "message", Str("".into()))?;
        self.assign(id, "\0hidden-constructor", Builtin(name))?;
        self.protos.insert(name, id);
        Ok(id)
    }
    fn make_error(&mut self, kind: &'static str, msg: &str) -> Result<Value> {
        let proto = self.proto(kind)?;
        let e = self.record(Some(proto))?;
        self.set(e.clone(), "message", Str(msg.into()))?;
        Ok(e)
    }
    /// Convert an interpreter error into a catchable TypeError.
    fn internal_error(&mut self, e: &str) -> Result<Value> {
        let (kind, msg) = match e.split_once(": ") {
            Some((k, m)) if builtins::is_error(k) => (builtins::error_name(k), m),
            _ => ("TypeError", e),
        };
        self.make_error(kind, msg)
    }
    fn property(&mut self, v: &Value, key: &str) -> Result<Value> {
        let r = self.raw_property(v, key)?;
        if let Accessor(pair) = r {
            let get = pair.0.clone();
            if matches!(get, Undefined) {
                return Ok(Undefined);
            }
            let d = self.depth + 1;
            return self.call_with(get, &[], d, v.clone());
        }
        Ok(r)
    }
    fn raw_property(&mut self, v: &Value, key: &str) -> Result<Value> {
        Ok(match (v, key) {
            (Ref(id), key) => {
                let id = *id;
                match self.cell(id) {
                    Cell::Map { entries, .. } if key == "size" => Num(entries.len() as f64),
                    Cell::Record { .. } if key == "constructor" => {
                        let c = self.lookup(id, "\0hidden-constructor")?;
                        if matches!(c, Undefined) {
                            Builtin("Object")
                        } else {
                            c
                        }
                    }
                    Cell::List(_) if key == "constructor" => Builtin("Array"),
                    Cell::RegExp { re, last } => {
                        self.regexp_property(re, last, key).unwrap_or(Undefined)
                    }
                    _ => self.lookup(id, key)?,
                }
            }
            (Element(id), "classList") => Classes(id.clone()),
            (Element(id), "textContent") => Str(self.elements[id]
                .text
                .clone()
                .ok_or("textContent needs a text leaf")?),
            (Element(id), "className") => Str(self.elements[id].class.clone()),
            (Element(id), "id") => Str(if id.starts_with(' ') {
                self.elements[id]
                    .attrs
                    .iter()
                    .find(|(k, _)| &**k == "id")
                    .map_or_else(|| "".into(), |(_, v)| v.clone())
            } else {
                id.clone()
            }),
            (Element(id), "tagName" | "nodeName") => {
                Str(self.elements[id].tag.to_ascii_uppercase().into())
            }
            (Element(id), "localName") => Str(self.elements[id].tag.clone()),
            (Element(id), "parentElement") => self.elements[id]
                .parent
                .clone()
                .filter(|p| &**p != DOCUMENT)
                .map_or(Null, Element),
            (Element(id), k) if k.len() > 2 && k.starts_with("on") => self.elements[id]
                .handlers
                .get(&k[2..])
                .cloned()
                .unwrap_or(Null),
            (Classes(id), "length") => {
                Num(self.elements[id].class.split_ascii_whitespace().count() as f64)
            }
            (Classes(id), "value") => Str(self.elements[id].class.clone()),
            (Event(i), k) => {
                let Some(e) = self.events.get(*i) else {
                    return Ok(Undefined);
                };
                let el = |k: &Text| {
                    if &**k == DOCUMENT {
                        Document
                    } else {
                        Element(k.clone())
                    }
                };
                match k {
                    "type" => Str(e.kind.clone()),
                    "target" | "srcElement" => el(&e.target),
                    "currentTarget" => e.current.as_ref().map_or(Null, el),
                    "eventPhase" => Num(e.phase.into()),
                    "bubbles" => Bool(e.bubbles),
                    "cancelable" => Bool(e.cancelable),
                    "defaultPrevented" => Bool(e.prevented && e.cancelable),
                    "key" => e.key.clone().map_or(Undefined, Str),
                    "isTrusted" => Bool(true),
                    _ => Undefined,
                }
            }
            (Str(s), "length") => Num(s.encode_utf16().count() as f64),
            (Str(s), k) if heap::index(k).is_some() => {
                let i = heap::index(k).unwrap();
                builtins::utf16_slice(s, i, i + 1).map_or(Undefined, Str)
            }
            (Str(_) | Num(_) | Bool(_), _) => Undefined,
            (Fn(f), "name") => Str(match &f.kind {
                Code::Function(i) => i.name.clone().unwrap_or_else(|| "".into()),
                Code::Fields(_) => "".into(),
            }),
            (Fn(f), "length") => Num(match &f.kind {
                Code::Function(i) => i.params.iter().take_while(|p| p.1.is_none()).count() as f64,
                Code::Fields(_) => 0.,
            }),
            (Builtin(name), key) => builtins::static_property(name, key).unwrap_or(Undefined),
            (Undefined | Null, _) => {
                return self.throw(
                    "TypeError",
                    &format!(
                        "Cannot read properties of {} (reading '{key}')",
                        self.describe(v)
                    ),
                );
            }
            (Document, "body" | "documentElement") => Null,
            (Console, "log" | "info" | "warn" | "error" | "debug") => Builtin("console.log"),
            (Element(_) | Document | Console | Fn(_) | Bound(_) | Classes(_) | Accessor(_), _) => {
                Undefined
            }
        })
    }
    fn set(&mut self, v: Value, key: &str, val: Value) -> Result<()> {
        if let Ref(id) = v {
            if key.starts_with('\0') {
                return Err("Invalid property name".into());
            }
            if let Some(pair) = self.find_accessor(id, key)? {
                let set = pair.1.clone();
                if matches!(set, Undefined) {
                    return self.throw(
                        "TypeError",
                        &format!("Cannot set property {key} of #<Object> which has only a getter"),
                    );
                }
                let d = self.depth + 1;
                self.call_with(set, &[val], d, v)?;
                return Ok(());
            }
            if let Cell::RegExp { .. } = self.cell(id) {
                if key != "lastIndex" {
                    return Err(format!("Cannot write {key} on a RegExp"));
                }
                if let Cell::RegExp { last, .. } = self.write(id) {
                    *last = val;
                }
                return Ok(());
            }
            return self.assign(id, key, val);
        }
        let Element(id) = v else {
            if v.nullish() {
                return self.throw(
                    "TypeError",
                    &format!(
                        "Cannot set properties of {} (setting '{key}')",
                        self.describe(&v)
                    ),
                );
            }
            return Err(format!("Cannot write {key} on this value"));
        };
        let str_val = if matches!(val, Null) {
            "".into()
        } else {
            self.stringify(&val)?
        };
        let el = self.elements.get_mut(&id).unwrap();
        match key {
            "textContent" | "innerText" if el.text.is_some() => {
                if str_val.len() > STRING_LIMIT {
                    return Err("String length limit".into());
                }
                el.text = Some(str_val);
                self.dirty.entry(id).or_default().0 = true
            }
            "className" => {
                if str_val.len() > STRING_LIMIT {
                    return Err("String length limit".into());
                }
                el.class = str_val;
                self.dirty.entry(id).or_default().1 = true
            }
            k if k.len() > 2 && k.len() <= 66 && k.starts_with("on") => match val {
                Null | Undefined => {
                    el.handlers.remove(&k[2..]);
                }
                f if f.is_callable() => {
                    el.handlers.insert(k[2..].into(), f);
                }
                _ => return Err("Expected handler function".into()),
            },
            _ => {
                return Err(format!(
                    "Cannot write {key}. Text changes require a text leaf"
                ));
            }
        }
        Ok(())
    }
    /// Text form of a property key.
    fn key_text(&mut self, k: &Value) -> Result<Text> {
        match k {
            Str(s) => Ok(s.clone()),
            Num(n) => Ok(number_text(*n)),
            _ => self.stringify(k),
        }
    }
    /// ToString, calling user toString methods on objects.
    fn stringify(&mut self, v: &Value) -> Result<Text> {
        Ok(match v {
            Null => "null".into(),
            Undefined => "undefined".into(),
            Bool(b) => b.to_string().into(),
            Num(n) => number_text(*n),
            Str(s) => s.clone(),
            Element(_) => "[object HTMLElement]".into(),
            Document => "[object HTMLDocument]".into(),
            Ref(id) => {
                let id = *id;
                match self.cell(id) {
                    Cell::List(items) => {
                        let items = items.clone();
                        let mut s = String::new();
                        self.spend(items.len())?;
                        for (i, x) in items.iter().enumerate() {
                            if i > 0 {
                                s.push(',')
                            }
                            if !x.nullish() {
                                if matches!(x, Ref(j) if *j == id) {
                                    continue;
                                }
                                s.push_str(&self.stringify(x)?)
                            }
                            if s.len() > STRING_LIMIT {
                                return Err("String length limit".into());
                            }
                        }
                        s.into()
                    }
                    Cell::Map { set, .. } => {
                        if *set {
                            "[object Set]".into()
                        } else {
                            "[object Map]".into()
                        }
                    }
                    Cell::Promise { .. } => "[object Promise]".into(),
                    Cell::RegExp { re, .. } => Self::regexp_text(re).into(),
                    Cell::Record { .. } => {
                        let f = self.lookup(id, "toString")?;
                        if f.is_callable() {
                            let r = self.call_with(f, &[], 1, Ref(id))?;
                            return self.stringify(&r);
                        }
                        if matches!(self.lookup(id, "\0error")?, Bool(true)) {
                            let name = self.lookup(id, "name")?;
                            let msg = self.lookup(id, "message")?;
                            let name = if name.nullish() {
                                "Error".into()
                            } else {
                                self.stringify(&name)?
                            };
                            let msg = self.stringify(&msg)?;
                            return Ok(if msg.is_empty() {
                                name
                            } else if name.is_empty() {
                                msg
                            } else {
                                format!("{name}: {msg}").into()
                            });
                        }
                        if self.is_class(id) {
                            return Ok("class".into());
                        }
                        "[object Object]".into()
                    }
                }
            }
            Fn(_) | Bound(_) | Builtin(_) => "function () { [native code] }".into(),
            _ => "[object Object]".into(),
        })
    }
    /// ToPrimitive with a number hint, for arithmetic and comparisons.
    fn primitive(&mut self, v: Value) -> Result<Value> {
        Ok(match v {
            Ref(id) if matches!(self.cell(id), Cell::Record { .. }) => {
                let f = self.lookup(id, "valueOf")?;
                if f.is_callable() {
                    let r = self.call_with(f, &[], 1, Ref(id))?;
                    if !matches!(r, Ref(_)) {
                        return Ok(r);
                    }
                }
                Str(self.stringify(&Ref(id))?)
            }
            Ref(_) | Element(_) | Document | Fn(_) | Bound(_) | Builtin(_) => {
                Str(self.stringify(&v)?)
            }
            v => v,
        })
    }
    fn numeric(&mut self, v: Value) -> Result<f64> {
        Ok(self.primitive(v)?.number())
    }
    fn binary(&mut self, op: &str, a: Value, b: Value) -> Result<Value> {
        match op {
            "===" | "!==" => return Ok(Bool(a.eq(&b, false) ^ (op == "!=="))),
            "==" | "!=" => {
                let eq = match (&a, &b) {
                    (Ref(_), Str(_) | Num(_) | Bool(_)) => {
                        let a = self.primitive(a.clone())?;
                        a.eq(&b, true)
                    }
                    (Str(_) | Num(_) | Bool(_), Ref(_)) => {
                        let b = self.primitive(b.clone())?;
                        a.eq(&b, true)
                    }
                    _ => a.eq(&b, true),
                };
                return Ok(Bool(eq ^ (op == "!=")));
            }
            "instanceof" => return self.instance_of(&a, &b).map(Bool),
            "in" => {
                let Ref(id) = b else {
                    return self.throw(
                        "TypeError",
                        "Cannot use 'in' operator to search for a key in a primitive",
                    );
                };
                let k = self.key_text(&a)?;
                return Ok(Bool(self.has(id, &k)));
            }
            _ => {}
        }
        let a = self.primitive(a)?;
        let b = self.primitive(b)?;
        if op == "+" && (matches!(a, Str(_)) || matches!(b, Str(_))) {
            let (l, r) = (self.stringify(&a)?, self.stringify(&b)?);
            if l.len() + r.len() > STRING_LIMIT {
                return Err("String length limit".into());
            }
            return Ok(Str(format!("{l}{r}").into()));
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
            "**" => builtins::pow(l, r),
            "&" => (int32(l) & int32(r)) as f64,
            "|" => (int32(l) | int32(r)) as f64,
            "^" => (int32(l) ^ int32(r)) as f64,
            "<<" => int32(l).wrapping_shl(int32(r) as u32 & 31) as f64,
            ">>" => int32(l).wrapping_shr(int32(r) as u32 & 31) as f64,
            ">>>" => (int32(l) as u32).wrapping_shr(int32(r) as u32 & 31) as f64,
            _ => return Err("Unsupported operator".into()),
        }))
    }
    fn instance_of(&mut self, a: &Value, b: &Value) -> Result<bool> {
        let target = match b {
            Ref(id) if self.is_class(*id) => match self.lookup(*id, "prototype")? {
                Ref(p) => p,
                _ => return Ok(false),
            },
            Builtin("Array") => {
                return Ok(matches!(a, Ref(i) if matches!(self.cell(*i), Cell::List(_))));
            }
            Builtin("Map") | Builtin("Set") => {
                let want = matches!(b, Builtin("Set"));
                return Ok(
                    matches!(a, Ref(i) if matches!(self.cell(*i), Cell::Map{set,..} if *set == want)),
                );
            }
            Builtin("Promise") => {
                return Ok(matches!(a, Ref(i) if matches!(self.cell(*i), Cell::Promise{..})));
            }
            Builtin("RegExp") => {
                return Ok(matches!(a, Ref(i) if matches!(self.cell(*i), Cell::RegExp{..})));
            }
            Builtin("Object") => return Ok(matches!(a, Ref(_) | Fn(_) | Bound(_))),
            Builtin("Function") => return Ok(a.is_callable()),
            Builtin(n) if builtins::is_error(n) => self.proto(builtins::error_name(n))?,
            _ => {
                return self.throw(
                    "TypeError",
                    "Right-hand side of 'instanceof' is not callable",
                );
            }
        };
        let &Ref(mut id) = a else { return Ok(false) };
        for _ in 0..64 {
            match self.cell(id) {
                Cell::Record {
                    parent: Some(p), ..
                } => {
                    if *p == target {
                        return Ok(true);
                    }
                    id = *p;
                }
                _ => return Ok(false),
            }
        }
        Err("Prototype depth limit".into())
    }
    fn method(&mut self, target: Value, key: &str, args: &[Value], d: usize) -> Result<Value> {
        match (&target, key) {
            (Ref(id), "then" | "catch" | "finally")
                if matches!(self.cell(*id), Cell::Promise { .. }) =>
            {
                let id = *id;
                let f = args.first().cloned().unwrap_or(Undefined);
                return match key {
                    "catch" => self.then(id, Undefined, f),
                    "finally" => {
                        let ok =
                            Bound(Rc::new((Builtin("\0finally"), f.clone(), vec![Bool(true)])));
                        let fail = Bound(Rc::new((Builtin("\0finally"), f, vec![Bool(false)])));
                        self.then(id, ok, fail)
                    }
                    _ => self.then(id, f, args.get(1).cloned().unwrap_or(Undefined)),
                };
            }
            (Ref(id), _)
                if matches!(self.cell(*id), Cell::List(_)) && heap::index(key).is_none() =>
            {
                let id = *id;
                if !matches!(self.lookup(id, key)?, Undefined) {
                    let f = self.lookup(id, key)?;
                    return self.call_with(f, args, d + 1, target);
                }
                return self.list_method(id, key, args, d);
            }
            (Ref(id), _) if matches!(self.cell(*id), Cell::Map { .. }) => {
                return self.map_method(*id, key, args, d);
            }
            (Ref(id), _) if matches!(self.cell(*id), Cell::RegExp { .. }) => {
                if let Some(v) = self.regexp_method(*id, key, args)? {
                    return Ok(v);
                }
            }
            (Ref(id), "hasOwnProperty") if matches!(self.lookup(*id, key)?, Undefined) => {
                let k = self.key_text(args.first().unwrap_or(&Undefined))?;
                return Ok(Bool(self.own(*id, &k)));
            }
            (Ref(id), "toString") if matches!(self.lookup(*id, key)?, Undefined) => {
                return Ok(Str(self.stringify(&target)?));
            }
            (Str(s), _) => {
                let s = s.clone();
                return self.string_method(&s, key, args, d);
            }
            (Num(n), _) => return builtins::number_method(*n, key, args),
            (Bool(b), "toString" | "valueOf") => {
                return Ok(if key == "valueOf" {
                    Bool(*b)
                } else {
                    Str(b.to_string().into())
                });
            }
            (Fn(_) | Bound(_) | Builtin(_), "call" | "apply" | "bind") if !matches!(target, Builtin(n) if builtins::static_property(n, key).is_some()) =>
            {
                let this = args.first().cloned().unwrap_or(Undefined);
                let rest = args.get(1..).unwrap_or(&[]);
                return match key {
                    "call" => self.call_with(target, rest, d + 1, this),
                    "apply" => {
                        let list = match rest.first() {
                            Some(Ref(id)) => self.iterate(&Ref(*id))?,
                            _ => vec![],
                        };
                        self.call_with(target, &list, d + 1, this)
                    }
                    _ => Ok(Bound(Rc::new((target, this, rest.to_vec())))),
                };
            }
            (Classes(id), "add" | "remove" | "contains" | "toggle") => {
                let id = id.clone();
                return self.class_list(id, key, args);
            }
            (Event(i), "preventDefault" | "stopPropagation" | "stopImmediatePropagation") => {
                let Some(e) = self.events.get_mut(*i) else {
                    return Ok(Undefined);
                };
                match key {
                    "preventDefault" => e.prevented = true,
                    "stopPropagation" => e.stopped = true,
                    _ => {
                        e.stopped = true;
                        e.immediate = true;
                    }
                }
                return Ok(Undefined);
            }
            (Document, "getElementById") => {
                let id = self.stringify(args.first().unwrap_or(&Undefined))?;
                return Ok(self
                    .elements
                    .get_key_value(&*id)
                    .filter(|(k, _)| !k.starts_with(' '))
                    .map_or(Null, |(id, _)| Element(id.clone())));
            }
            (
                Document | Element(_),
                "querySelector" | "querySelectorAll" | "matches" | "closest",
            ) => {
                return self.select(&target, key, args);
            }
            (Element(id), "getAttribute" | "hasAttribute") => {
                let name = self.stringify(args.first().unwrap_or(&Undefined))?;
                let name = name.to_ascii_lowercase();
                let v = self.attribute(id, &name);
                return Ok(if key == "hasAttribute" {
                    Bool(v.is_some())
                } else {
                    v.map_or(Null, Str)
                });
            }
            (Element(_) | Document, "addEventListener" | "removeEventListener") => {
                let id: Text = match &target {
                    Element(id) => id.clone(),
                    _ => DOCUMENT.into(),
                };
                return self.listener(id, key == "addEventListener", args);
            }
            (Element(_) | Document, "dispatchEvent") => {
                let id: Text = match &target {
                    Element(id) => id.clone(),
                    _ => DOCUMENT.into(),
                };
                let Some(Ref(e)) = args.first() else {
                    return Err("dispatchEvent needs an Event".into());
                };
                let e = *e;
                let kind = self.lookup(e, "type")?;
                let kind = self.stringify(&kind)?;
                let bubbles = self.lookup(e, "bubbles")?.truth();
                let cancelable = self.lookup(e, "cancelable")?.truth();
                let prevented = self.fire_event(
                    &id,
                    EventInit {
                        kind: &kind,
                        bubbles,
                        cancelable,
                        key: None,
                    },
                    d + 1,
                )?;
                return Ok(Bool(!prevented));
            }
            (Element(id), "click") => {
                let id = id.clone();
                self.fire_event(&id, EventInit::new("click"), d + 1)?;
                return Ok(Undefined);
            }
            (Element(id), "contains") => {
                let Some(Element(other)) = args.first() else {
                    return Ok(Bool(false));
                };
                let mut cur = Some(other.clone());
                while let Some(k) = cur {
                    if k == *id {
                        return Ok(Bool(true));
                    }
                    cur = self.elements[&k].parent.clone();
                }
                return Ok(Bool(false));
            }
            (Console, "log" | "info" | "warn" | "error" | "debug") => {
                let mut line = String::new();
                for (i, v) in args.iter().enumerate() {
                    if i > 0 {
                        line.push(' ')
                    }
                    let text = match v {
                        Str(s) => s.to_string(),
                        _ => self.inspect(v, 0)?,
                    };
                    line.push_str(&text);
                    if line.len() >= 512 {
                        break;
                    }
                }
                self.log = line.chars().take(512).collect::<String>().into();
                return Ok(Undefined);
            }
            (Builtin(name), _) => {
                if let Some(f) = builtins::static_property(name, key) {
                    return self.call_with(f, args, d + 1, target);
                }
            }
            _ => {}
        }
        let f = self.property(&target, key)?;
        if !f.is_callable() {
            return self.throw(
                "TypeError",
                &format!("{}.{key} is not a function", self.short(&target)),
            );
        }
        self.call_with(f, args, d + 1, target)
    }
    fn short(&self, v: &Value) -> String {
        match v {
            Ref(id) if matches!(self.cell(*id), Cell::List(_)) => "array".into(),
            Ref(_) => "object".into(),
            Element(id) => format!("#{id}"),
            Document => "document".into(),
            Console => "console".into(),
            Str(_) => "string".into(),
            Num(_) => "number".into(),
            _ => self.describe(v),
        }
    }
    /// Display text for error messages and uncaught exceptions.
    fn describe(&self, v: &Value) -> String {
        match v {
            Str(s) => s.to_string(),
            Num(n) => number_text(*n).to_string(),
            Bool(b) => b.to_string(),
            Null => "null".into(),
            Undefined => "undefined".into(),
            Ref(id) => {
                if let Cell::Record { .. } = self.cell(*id)
                    && matches!(self.lookup(*id, "\0error"), Ok(Bool(true)))
                {
                    let name = match self.lookup(*id, "name") {
                        Ok(Str(s)) => s,
                        _ => "Error".into(),
                    };
                    let msg = match self.lookup(*id, "message") {
                        Ok(Str(s)) => s,
                        _ => "".into(),
                    };
                    return if msg.is_empty() {
                        name.to_string()
                    } else {
                        format!("{name}: {msg}")
                    };
                }
                if matches!(self.cell(*id), Cell::List(_)) {
                    "array".into()
                } else {
                    "object".into()
                }
            }
            Fn(_) | Bound(_) | Builtin(_) => "function".into(),
            Element(id) => format!("#{id}"),
            _ => "object".into(),
        }
    }
    fn class_list(&mut self, id: Text, key: &str, args: &[Value]) -> Result<Value> {
        let Some(Str(word)) = args.first() else {
            return Err("Expected class token".into());
        };
        if word.is_empty() || word.chars().any(|c| c.is_ascii_whitespace()) {
            return self.throw("SyntaxError", "Invalid class token");
        }
        let class = self.elements[&id].class.clone();
        let mut tokens: Vec<&str> = class.split_ascii_whitespace().collect();
        let present = tokens.contains(&word.as_ref());
        if key == "contains" {
            return Ok(Bool(present));
        }
        let keep = match key {
            "toggle" => args.get(1).map_or(!present, Value::truth),
            "add" => true,
            _ => false,
        };
        // add and remove accept several tokens.
        let words: Vec<Text> = if key == "toggle" {
            vec![word.clone()]
        } else {
            let mut v = vec![];
            for a in args {
                let Str(w) = a else {
                    return Err("Expected class token".into());
                };
                if w.is_empty() || w.chars().any(|c| c.is_ascii_whitespace()) {
                    return self.throw("SyntaxError", "Invalid class token");
                }
                v.push(w.clone());
            }
            v
        };
        let mut changed = false;
        for w in &words {
            let present = tokens.contains(&w.as_ref());
            if keep && !present {
                tokens.push(w);
                changed = true;
            } else if !keep && present {
                tokens.retain(|x| *x != w.as_ref());
                changed = true;
            }
        }
        if changed {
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
    fn listener(&mut self, id: Text, add: bool, args: &[Value]) -> Result<Value> {
        let (Some(Str(kind)), Some(f)) = (args.first(), args.get(1)) else {
            return Err("Expected event type and listener".into());
        };
        if f.nullish() {
            return Ok(Undefined);
        }
        if !f.is_callable() || kind.is_empty() || kind.len() > 64 {
            return Err("Expected listener function".into());
        }
        let (capture, once) = match args.get(2) {
            Some(Ref(o)) => {
                let o = *o;
                (
                    self.lookup(o, "capture")?.truth(),
                    self.lookup(o, "once")?.truth(),
                )
            }
            Some(v) => (v.truth(), false),
            None => (false, false),
        };
        let list = &mut self.elements.get_mut(&id).unwrap().listeners;
        let pos = list
            .iter()
            .position(|l| l.kind == *kind && l.capture == capture && l.f.eq(f, false));
        if add {
            if pos.is_none() {
                if list.len() >= 32 {
                    return Err("Event listener limit".into());
                }
                list.push(Listener {
                    kind: kind.clone(),
                    f: f.clone(),
                    capture,
                    once,
                });
            }
        } else if let Some(i) = pos {
            list.remove(i);
        }
        Ok(Undefined)
    }
    /// Node-style display for console.log.
    fn inspect(&mut self, v: &Value, depth: usize) -> Result<String> {
        self.spend(1)?;
        Ok(match v {
            Str(s) if depth > 0 => builtins::quote_single(s),
            Num(n) if *n == 0. && n.is_sign_negative() => "-0".into(),
            Fn(f) => match &f.kind {
                Code::Function(i) => match &i.name {
                    Some(n) if !n.is_empty() => format!("[Function: {n}]"),
                    _ => "[Function (anonymous)]".into(),
                },
                Code::Fields(_) => "[Function]".into(),
            },
            Bound(_) => "[Function: bound]".into(),
            Accessor(pair) => match (pair.0.nullish(), pair.1.nullish()) {
                (false, false) => "[Getter/Setter]".into(),
                (false, true) => "[Getter]".into(),
                _ => "[Setter]".into(),
            },
            Builtin(n) => format!("[Function: {}]", n.rsplit('.').next().unwrap_or(n)),
            Element(id) => format!("<#{id}>"),
            Ref(id) => {
                let id = *id;
                if self.is_class(id) {
                    let name = self.lookup(id, "name")?;
                    let name = self.stringify(&name)?;
                    return Ok(if name.is_empty() {
                        "[class (anonymous)]".into()
                    } else {
                        format!("[class {name}]")
                    });
                }
                if matches!(self.lookup(id, "\0error")?, Bool(true))
                    && matches!(self.cell(id), Cell::Record { .. })
                {
                    let s = self.stringify(v)?;
                    return Ok(if depth > 0 {
                        format!("[{s}]")
                    } else {
                        s.to_string()
                    });
                }
                match self.cell(id).clone() {
                    Cell::List(items) => {
                        if depth > 2 {
                            return Ok("[Array]".into());
                        }
                        let named = match self.extras.get(&id).copied() {
                            Some(e) => self.enumerable(e)?.into_iter().map(|k| (e, k)).collect(),
                            None => vec![],
                        };
                        if items.is_empty() && named.is_empty() {
                            return Ok("[]".into());
                        }
                        let mut parts = vec![];
                        for x in &items {
                            parts.push(if matches!(x, Ref(j) if *j == id) {
                                "[Circular *1]".into()
                            } else {
                                self.inspect(x, depth + 1)?
                            });
                        }
                        for (e, k) in named {
                            let x = self.lookup(e, &k)?;
                            let shown = self.inspect(&x, depth + 1)?;
                            parts.push(format!("{}: {shown}", builtins::key_display(&k)));
                        }
                        format!("[ {} ]", parts.join(", "))
                    }
                    Cell::Map { set, entries } => {
                        let name = if set { "Set" } else { "Map" };
                        if entries.is_empty() {
                            return Ok(format!("{name}(0) {{}}"));
                        }
                        if depth > 2 {
                            return Ok(format!("[{name}]"));
                        }
                        let mut parts = vec![];
                        for (k, x) in &entries {
                            parts.push(if set {
                                self.inspect(k, depth + 1)?
                            } else {
                                format!(
                                    "{} => {}",
                                    self.inspect(k, depth + 1)?,
                                    self.inspect(x, depth + 1)?
                                )
                            });
                        }
                        format!("{name}({}) {{ {} }}", entries.len(), parts.join(", "))
                    }
                    Cell::Promise { result, .. } => match result {
                        Some((true, x)) => {
                            format!("Promise {{ {} }}", self.inspect(&x, depth + 1)?)
                        }
                        Some((false, x)) => {
                            format!("Promise {{ <rejected> {} }}", self.inspect(&x, depth + 1)?)
                        }
                        None => "Promise { <pending> }".into(),
                    },
                    Cell::RegExp { re, .. } => Self::regexp_text(&re),
                    Cell::Record { .. } => {
                        if depth > 2 {
                            return Ok("[Object]".into());
                        }
                        let keys = self.enumerable(id)?;
                        let mut parts = vec![];
                        for k in keys {
                            let x = self.lookup(id, &k)?;
                            let shown = if matches!(x, Ref(j) if j == id) {
                                "[Circular *1]".into()
                            } else {
                                self.inspect(&x, depth + 1)?
                            };
                            parts.push(format!("{}: {shown}", builtins::key_display(&k)));
                        }
                        let mut prefix = if matches!(self.own_get(id, "\0nullproto")?, Bool(true)) {
                            "[Object: null prototype] ".to_string()
                        } else {
                            String::new()
                        };
                        // Instances of a named class show the class name.
                        if matches!(self.own_get(id, "\0hidden-constructor")?, Undefined)
                            && let Ref(c) = self.lookup(id, "\0hidden-constructor")?
                            && self.is_class(c)
                            && let Str(n) = self.lookup(c, "name")?
                            && !n.is_empty()
                        {
                            prefix = format!("{n} ");
                        }
                        if parts.is_empty() {
                            return Ok(format!("{prefix}{{}}"));
                        }
                        format!("{prefix}{{ {} }}", parts.join(", "))
                    }
                }
            }
            other => self.stringify(other)?.to_string(),
        })
    }
    // Evaluate a member chain. None means an optional link short-circuited.
    fn chain(&mut self, p: &Rc<Program>, at: Id, s: usize, d: usize) -> Result<Option<Value>> {
        match &p.code[at] {
            Node::Member(obj, key, optional) => {
                let Some(v) = self.chain(p, *obj, s, d + 1)? else {
                    return Ok(None);
                };
                if *optional && v.nullish() {
                    return Ok(None);
                }
                self.property(&v, key).map(Some)
            }
            Node::Index(obj, k, optional) => {
                let Some(v) = self.chain(p, *obj, s, d + 1)? else {
                    return Ok(None);
                };
                if *optional && v.nullish() {
                    return Ok(None);
                }
                let k = self.eval(p, *k, s, d + 1)?;
                let k = self.key_text(&k)?;
                self.property(&v, &k).map(Some)
            }
            Node::Call(callee, exprs, optional) => {
                let (target, method) = match &p.code[*callee] {
                    Node::Member(obj, key, opt) => {
                        let Some(t) = self.chain(p, *obj, s, d + 1)? else {
                            return Ok(None);
                        };
                        if *opt && t.nullish() {
                            return Ok(None);
                        }
                        (t, Some(key.clone()))
                    }
                    Node::Index(obj, k, opt) => {
                        let Some(t) = self.chain(p, *obj, s, d + 1)? else {
                            return Ok(None);
                        };
                        if *opt && t.nullish() {
                            return Ok(None);
                        }
                        let k = self.eval(p, *k, s, d + 1)?;
                        (t, Some(self.key_text(&k)?))
                    }
                    Node::Super => {
                        // super(...) inside a derived constructor.
                        let args = self.args(p, exprs, s, d)?;
                        let home = self.get(s, "\0home")?;
                        let this = self.get(s, "this")?;
                        let Ref(home) = home else {
                            return Err("'super' keyword unexpected here".into());
                        };
                        let class = self.lookup(home, "\0hidden-constructor")?;
                        let Ref(cid) = class else {
                            return Err("'super' keyword unexpected here".into());
                        };
                        let parent = self.own_get(cid, "\0parent")?;
                        self.super_call(&parent, this.clone(), &args, d + 1)?;
                        self.init_fields(cid, &this, d + 1)?;
                        return Ok(Some(Undefined));
                    }
                    _ => {
                        let Some(f) = self.chain(p, *callee, s, d + 1)? else {
                            return Ok(None);
                        };
                        (f, None)
                    }
                };
                if let (Some(key), Node::Member(obj, ..)) = (&method, &p.code[*callee])
                    && matches!(p.code[*obj], Node::Super)
                {
                    let f = self.property(&target, key)?;
                    let this = self.get(s, "this")?;
                    let args = self.args(p, exprs, s, d)?;
                    return self.call_with(f, &args, d + 1, this).map(Some);
                }
                if *optional {
                    let f = match &method {
                        Some(k) => self.property(&target, k)?,
                        None => target.clone(),
                    };
                    if f.nullish() {
                        return Ok(None);
                    }
                }
                let args = self.args(p, exprs, s, d)?;
                if let Some(key) = method {
                    self.method(target, &key, &args, d + 1).map(Some)
                } else {
                    self.invoke(target, &args, d + 1).map(Some)
                }
            }
            Node::Super => {
                // super.x reads from the parent of the method's home object.
                let home = self.get(s, "\0home")?;
                let Ref(home) = home else {
                    return Err("'super' keyword unexpected here".into());
                };
                match self.cell(home) {
                    Cell::Record {
                        parent: Some(pp), ..
                    } => Ok(Some(Ref(*pp))),
                    _ => Ok(Some(Builtin("Object"))),
                }
            }
            _ => self.eval(p, at, s, d).map(Some),
        }
    }
    fn args(&mut self, p: &Rc<Program>, exprs: &[Id], s: usize, d: usize) -> Result<Vec<Value>> {
        let mut args = vec![];
        for id in exprs {
            if let Node::Spread(e) = &p.code[*id] {
                let v = self.eval(p, *e, s, d + 1)?;
                args.extend(self.iterate(&v)?);
                if args.len() > 512 {
                    return Err("Argument count limit".into());
                }
            } else {
                args.push(self.eval(p, *id, s, d + 1)?)
            }
        }
        Ok(args)
    }
    fn eval(&mut self, p: &Rc<Program>, at: Id, s: usize, d: usize) -> Result<Value> {
        self.tick(d)?;
        match &p.code[at] {
            Node::Object(fields) => {
                let obj = self.record(None)?;
                for prop in fields {
                    match prop {
                        Prop::Field(k, expr) => {
                            let k = self.class_key(p, k, s, d)?;
                            let val = if let Node::Function(info) = &p.code[*expr]
                                && !info.arrow
                            {
                                let Ref(home) = obj else { unreachable!() };
                                self.closure(p, *expr, s, Some(home))
                            } else {
                                self.eval(p, *expr, s, d + 1)?
                            };
                            self.set(obj.clone(), &k, val)?;
                        }
                        Prop::Accessor(k, expr, setter) => {
                            let k = self.class_key(p, k, s, d)?;
                            let Ref(home) = obj else { unreachable!() };
                            let f = self.closure(p, *expr, s, Some(home));
                            self.define_accessor(home, &k, f, *setter)?;
                        }
                        Prop::Spread(e) => {
                            let v = self.eval(p, *e, s, d + 1)?;
                            match &v {
                                Ref(id) => {
                                    let id = *id;
                                    for k in self.enumerable(id)? {
                                        let x = self.property(&Ref(id), &k)?;
                                        self.set(obj.clone(), &k, x)?;
                                    }
                                }
                                Str(t) => {
                                    for (i, c) in t.chars().enumerate() {
                                        self.set(
                                            obj.clone(),
                                            &i.to_string(),
                                            Str(c.to_string().into()),
                                        )?;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Ok(obj)
            }
            Node::Array(expressions) => {
                let mut items = vec![];
                for expr in expressions {
                    match expr {
                        None => return Err("Sparse arrays are not supported".into()),
                        Some(e) => {
                            if let Node::Spread(inner) = &p.code[*e] {
                                let v = self.eval(p, *inner, s, d + 1)?;
                                items.extend(self.iterate(&v)?);
                            } else {
                                items.push(self.eval(p, *e, s, d + 1)?)
                            }
                        }
                    }
                }
                self.list(items)
            }
            Node::Template(parts, exprs) => {
                let mut out = String::from(&*parts[0]);
                for (i, e) in exprs.iter().enumerate() {
                    let v = self.eval(p, *e, s, d + 1)?;
                    out.push_str(&self.stringify(&v)?);
                    out.push_str(&parts[i + 1]);
                    if out.len() > STRING_LIMIT {
                        return Err("String length limit".into());
                    }
                }
                Ok(Str(out.into()))
            }
            Node::Number(n) => Ok(Num(*n)),
            Node::String(x) => Ok(Str(x.clone())),
            Node::Regex(re) => self.regexp(re.clone()),
            Node::Await(_) => Err(
                "await is supported as a statement, a declaration initializer, an assignment or a return value"
                    .into(),
            ),
            Node::Name(k) => self.get(s, k),
            Node::This => self.get(s, "this"),
            Node::Function(..) => Ok(self.closure(p, at, s, None)),
            Node::Class(info) => {
                let info = info.clone();
                self.make_class(p, at, &info, s, d)
            }
            Node::Member(..) | Node::Index(..) | Node::Call(..) | Node::Super => {
                Ok(self.chain(p, at, s, d)?.unwrap_or(Undefined))
            }
            Node::New(callee, exprs) => {
                let c = self.eval(p, *callee, s, d + 1)?;
                let args = self.args(p, exprs, s, d)?;
                self.construct(c, &args, d + 1)
            }
            Node::Spread(_) => Err("Unexpected spread".into()),
            Node::Sequence(list) => {
                let mut v = Undefined;
                for e in list {
                    v = self.eval(p, *e, s, d + 1)?;
                }
                Ok(v)
            }
            Node::Unary(op, id) => {
                if *op == "typeof" {
                    if let Node::Name(k) = &p.code[*id]
                        && self.get(s, k).is_err()
                    {
                        return Ok(Str("undefined".into()));
                    }
                    let v = self.eval(p, *id, s, d + 1)?;
                    return Ok(Str(self.type_of(&v).into()));
                }
                if *op == "delete" {
                    let (obj, key) = match &p.code[*id] {
                        Node::Member(o, k, _) => (self.eval(p, *o, s, d + 1)?, k.clone()),
                        Node::Index(o, k, _) => {
                            let o = self.eval(p, *o, s, d + 1)?;
                            let k = self.eval(p, *k, s, d + 1)?;
                            (o, self.key_text(&k)?)
                        }
                        _ => return Ok(Bool(true)),
                    };
                    if let Ref(oid) = obj {
                        self.remove(oid, &key)?;
                    }
                    return Ok(Bool(true));
                }
                let v = self.eval(p, *id, s, d + 1)?;
                Ok(match *op {
                    "!" => Bool(!v.truth()),
                    "-" => Num(-self.numeric(v)?),
                    "~" => Num(!int32(self.numeric(v)?) as f64),
                    "void" => Undefined,
                    _ => Num(self.numeric(v)?),
                })
            }
            Node::Choose(test, yes, no) => {
                let passed = self.eval(p, *test, s, d + 1)?.truth();
                self.eval(p, if passed { *yes } else { *no }, s, d + 1)
            }
            Node::Binary(op, left, right) => {
                let a = self.eval(p, *left, s, d + 1)?;
                match *op {
                    "&&" | "||" => {
                        return if a.truth() == (*op == "||") {
                            Ok(a)
                        } else {
                            self.eval(p, *right, s, d + 1)
                        };
                    }
                    "??" => {
                        return if a.nullish() {
                            self.eval(p, *right, s, d + 1)
                        } else {
                            Ok(a)
                        };
                    }
                    _ => {}
                }
                let b = self.eval(p, *right, s, d + 1)?;
                self.binary(op, a, b)
            }
            Node::Destructure(pat, value) => {
                let v = self.eval(p, *value, s, d + 1)?;
                self.bind(p, pat, v.clone(), s, None, d + 1)?;
                Ok(v)
            }
            Node::Prefix(op, target) => {
                let old = self.eval(p, *target, s, d + 1)?;
                let n = self.numeric(old)? + if *op == "++" { 1. } else { -1. };
                self.store(p, *target, Num(n), s, d)?;
                Ok(Num(n))
            }
            Node::Update(lhs, op, rhs) => {
                let (obj, key) = match &p.code[*lhs] {
                    Node::Name(k) => (None, k.clone()),
                    Node::Member(o, k, _) => (Some(self.eval(p, *o, s, d + 1)?), k.clone()),
                    Node::Index(o, k, _) => {
                        let o = self.eval(p, *o, s, d + 1)?;
                        let k = self.eval(p, *k, s, d + 1)?;
                        (Some(o), self.key_text(&k)?)
                    }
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
                    match *op {
                        "=" => self.eval(p, *id, s, d + 1)?,
                        "&&=" | "||=" | "??=" => {
                            let skip = match *op {
                                "&&=" => !old.truth(),
                                "||=" => old.truth(),
                                _ => !old.nullish(),
                            };
                            if skip {
                                return Ok(old);
                            }
                            self.eval(p, *id, s, d + 1)?
                        }
                        _ => {
                            let r = self.eval(p, *id, s, d + 1)?;
                            self.binary(&op[..op.len() - 1], old.clone(), r)?
                        }
                    }
                } else {
                    let n = self.numeric(old.clone())?;
                    let val = Num(n + if *op == "++" { 1. } else { -1. });
                    if let Some(v) = obj {
                        self.set(v, key, val)?
                    } else {
                        self.assign_name(s, key, val)?
                    }
                    return Ok(Num(n));
                };
                if let Some(v) = obj {
                    self.set(v, key, val.clone())?
                } else {
                    self.assign_name(s, key, val.clone())?
                }
                Ok(val)
            }
            _ => Err("Expected expression".into()),
        }
    }
    fn store(&mut self, p: &Rc<Program>, target: Id, v: Value, s: usize, d: usize) -> Result<()> {
        match &p.code[target] {
            Node::Name(k) => self.assign_name(s, k, v),
            Node::Member(o, k, _) => {
                let o = self.eval(p, *o, s, d + 1)?;
                self.set(o, k, v)
            }
            Node::Index(o, k, _) => {
                let o = self.eval(p, *o, s, d + 1)?;
                let k = self.eval(p, *k, s, d + 1)?;
                let k = self.key_text(&k)?;
                self.set(o, &k, v)
            }
            _ => Err("Invalid update target".into()),
        }
    }
    fn type_of(&self, v: &Value) -> &'static str {
        match v {
            Undefined => "undefined",
            Null => "object",
            Bool(_) => "boolean",
            Num(_) => "number",
            Str(_) => "string",
            Builtin("Math" | "JSON") => "object",
            Fn(_) | Bound(_) | Builtin(_) => "function",
            Ref(id) if self.is_class(*id) => "function",
            _ => "object",
        }
    }
}
#[cfg(test)]
mod tests;
