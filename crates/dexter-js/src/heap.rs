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
fn index(key: &str) -> Option<usize> {
    if key.is_empty()
        || !key.bytes().all(|b| b.is_ascii_digit())
        || key.len() > 1 && key.starts_with('0')
    {
        return None;
    }
    key.parse().ok()
}
impl Runtime {
    pub(super) fn alloc(&mut self, item: Cell) -> Result<usize> {
        let id = self
            .heap
            .iter()
            .position(Option::is_none)
            .unwrap_or(self.heap.len());
        if id >= 512 {
            return Err("Heap object limit".into());
        }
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
    fn write(&mut self, id: usize) -> &mut Cell {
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
        for _ in 0..32 {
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
    pub(super) fn assign(&mut self, id: usize, key: &str, value: Value) -> Result<()> {
        if key.len() > 128 {
            return Err("Property name limit".into());
        }
        match self.write(id) {
            Cell::Record { fields, .. } => {
                if let Some((_, v)) = fields.iter_mut().find(|(k, _)| k.as_ref() == key) {
                    *v = value
                } else if fields.len() < 128 {
                    fields.push((key.into(), value))
                } else {
                    return Err("Property count limit".into());
                }
            }
            Cell::List(items) if key == "length" => {
                let size = value.number();
                if !(0.0..=512.).contains(&size) || size.fract() != 0.0 {
                    return Err("Invalid array length".into());
                }
                items.resize(size as usize, Undefined)
            }
            Cell::List(items) => {
                let i = index(key)
                    .filter(|i| *i < 512)
                    .ok_or("Invalid or oversized array index")?;
                if i >= items.len() {
                    items.resize(i + 1, Undefined)
                }
                items[i] = value;
            }
            _ => return Err("Cannot write this object".into()),
        }
        Ok(())
    }
    pub(super) fn keys(&mut self, id: usize) -> Result<Value> {
        let keys = match self.cell(id) {
            Cell::List(items) => (0..items.len())
                .map(|i| Str(i.to_string().into()))
                .collect(),
            Cell::Record { fields, .. } => {
                // Integer indices precede the remaining keys in insertion order.
                // 2^32 - 1 is an ordinary string key, never an array index.
                let mut keys: Vec<_> = fields.iter().map(|(k, _)| k.clone()).collect();
                keys.sort_by_key(|s| {
                    index(s)
                        .filter(|i| *i < u32::MAX as usize)
                        .unwrap_or(usize::MAX)
                });
                keys.into_iter().map(Str).collect()
            }
            _ => vec![],
        };
        self.list(keys)
    }
    pub(super) fn list_method(
        &mut self,
        id: usize,
        key: &str,
        args: &[Value],
        d: usize,
    ) -> Result<Value> {
        let Cell::List(items) = self.cell(id) else {
            unreachable!()
        };
        let len = items.len();
        match key {
            "push" | "pop" => {
                let Cell::List(items) = self.write(id) else {
                    unreachable!()
                };
                if key == "pop" {
                    return Ok(items.pop().unwrap_or(Undefined));
                }
                if items.len() + args.len() > 512 {
                    return Err("Array size limit".into());
                }
                items.extend_from_slice(args);
                Ok(Num(items.len() as f64))
            }
            "join" => {
                let sep = match args.first() {
                    None | Some(Undefined) => ",".into(),
                    Some(v) => v.string(),
                };
                let mut s = String::new();
                for (i, v) in items.iter().enumerate() {
                    if i > 0 {
                        s.push_str(&sep)
                    }
                    if !matches!(v, Undefined | Null) {
                        s.push_str(&v.string())
                    }
                    if s.len() > STRING_LIMIT {
                        return Err("String length limit".into());
                    }
                }
                self.fuel = self.fuel.checked_sub(len).ok_or("Execution step limit")?;
                Ok(Str(s.into()))
            }
            "includes" => {
                let item = args.first().unwrap_or(&Undefined);
                let found = items.iter().any(|v| {
                    v.eq(item, false)
                        || matches!((v,item),(Num(a),Num(b)) if a.is_nan()&&b.is_nan())
                });
                self.fuel = self.fuel.checked_sub(len).ok_or("Execution step limit")?;
                Ok(Bool(found))
            }
            "map" | "filter" | "forEach" | "reduce" => {
                let Some(f @ Fn(_)) = args.first() else {
                    return Err("Expected callback".into());
                };
                let mut out = Vec::new();
                let mut acc = args.get(1).cloned();
                for i in 0..len {
                    let Cell::List(items) = self.cell(id) else {
                        unreachable!()
                    };
                    let Some(v) = items.get(i).cloned() else {
                        continue;
                    };
                    let idx = Num(i as f64);
                    if key == "reduce" {
                        acc = Some(if let Some(a) = acc {
                            self.invoke(f.clone(), &[a, v, idx, Ref(id)], d + 1)?
                        } else {
                            v
                        });
                    } else {
                        let value = self.invoke(f.clone(), &[v.clone(), idx, Ref(id)], d + 1)?;
                        if key == "map" {
                            out.push(value)
                        } else if key == "filter" && value.truth() {
                            out.push(v)
                        }
                    }
                }
                match key {
                    "reduce" => acc.ok_or("Empty reduction needs initial value".into()),
                    "forEach" => Ok(Undefined),
                    _ => self.list(out),
                }
            }
            _ => Err(format!("Unsupported array method {key}")),
        }
    }
    pub(super) fn enqueue(&mut self, job: Job) -> Result<()> {
        if self.jobs.len() >= 128 {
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
        Ok(Ref(self.alloc(Cell::Promise {
            result: Some((ok, value)),
            waiting: vec![],
        })?))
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
    fn settle(&mut self, id: usize, ok: bool, value: Value) -> Result<()> {
        if ok
            && let Ref(from) = value
            && matches!(self.cell(from), Cell::Promise { .. })
        {
            if from == id {
                return Err("Cyclic promise resolution".into());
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
        *result = Some((ok, value.clone()));
        for r in std::mem::take(waiting) {
            self.enqueue(Job::Then(r, ok, value.clone()))?
        }
        Ok(())
    }
    pub(super) fn drain(&mut self) -> Result<()> {
        let mut steps = 0;
        while let Some(job) = self.jobs.pop_front() {
            steps += 1;
            if steps > 128 {
                return Err("Microtask step limit".into());
            }
            self.tick(0)?;
            match job {
                Job::Call(f) => {
                    self.invoke(f, &[], 0)?;
                }
                Job::Then(r, ok, v) => {
                    let cb = if ok { r.ok } else { r.fail };
                    if matches!(cb, Fn(_)) {
                        let val = self.invoke(cb, &[v], 0)?;
                        self.settle(r.next, true, val)?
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
        let trace = |v: &Value, work: &mut Vec<Edge>| match v {
            Fn(f) => work.push(Edge::Env(f.scope)),
            Ref(id) => work.push(Edge::Object(*id)),
            _ => (),
        };
        todo.extend(self.timers.values().map(|t| Edge::Env(t.callback.scope)));
        for el in self.elements.values() {
            for v in el.listeners.iter().chain(&el.onclick) {
                trace(v, &mut todo)
            }
        }
        let mut env = vec![false; self.scopes.len()];
        let mut live = vec![false; self.heap.len()];
        while let Some(edge) = todo.pop() {
            match edge {
                Edge::Env(i) => {
                    if std::mem::replace(&mut env[i], true) {
                        continue;
                    }
                    let scope = self.scopes[i].as_ref().unwrap();
                    if let Some(p) = scope.parent {
                        todo.push(Edge::Env(p))
                    }
                    for (v, _) in scope.vars.values() {
                        trace(v, &mut todo)
                    }
                }
                Edge::Object(i) => {
                    if std::mem::replace(&mut live[i], true) {
                        continue;
                    }
                    match self.cell(i) {
                        Cell::List(items) => {
                            for v in items {
                                trace(v, &mut todo)
                            }
                        }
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
                                todo.push(Edge::Object(r.next))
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
        for (slot, keep) in self.heap.iter_mut().zip(live) {
            if !keep {
                *slot = None
            }
        }
    }
}
