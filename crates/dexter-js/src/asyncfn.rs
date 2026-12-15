//! Async functions. A call returns a promise and runs its body on an
//! explicit statement stack, so the body can stop at an await and resume
//! from a promise reaction without native coroutines. Statements without
//! await run through the ordinary interpreter. An await may stand as a
//! whole expression statement, a declaration initializer, the right side
//! of a plain assignment or a return value, inside blocks, if, loops,
//! labels and try/catch/finally at any depth.
use super::syntax::{Kind, Node, Program};
use super::*;

/// Pending async calls at once.
const ASYNC_LIMIT: usize = 64;

#[derive(Clone)]
pub(super) enum Done {
    Normal,
    Return(Value),
    Break(Option<Text>),
    Continue(Option<Text>),
    /// A catchable exception: its message and thrown value.
    Throw(String, Option<Value>),
}

#[derive(Clone)]
enum Frame {
    /// Statements of a block or function body.
    Seq {
        list: Rc<[Id]>,
        idx: usize,
        scope: usize,
    },
    /// A label around a statement other than a loop.
    Label(Text),
    While {
        node: Id,
        scope: usize,
        label: Option<Text>,
        first: bool,
    },
    For {
        node: Id,
        env: usize,
        outer: usize,
        label: Option<Text>,
        first: bool,
    },
    ForEach {
        node: Id,
        items: Rc<[Value]>,
        idx: usize,
        scope: usize,
        label: Option<Text>,
    },
    /// Phase 0 body, 1 catch, 2 finally with the completion to restore.
    Try {
        node: Id,
        scope: usize,
        phase: u8,
        pending: Option<Done>,
    },
}

#[derive(Clone)]
pub(super) struct Cont {
    code: Rc<Program>,
    stack: Vec<Frame>,
    promise: usize,
    /// The statement waiting on a promise and its scope.
    waiting: Option<(Id, usize)>,
}

enum Step {
    Run(Id, usize),
    Done(Done),
}

impl Runtime {
    pub(super) fn trace_conts(&self, roots: &mut Vec<Value>, envs: &mut Vec<usize>) {
        for k in self.conts.values() {
            roots.push(Ref(k.promise));
            if let Some((_, s)) = k.waiting {
                envs.push(s)
            }
            for f in &k.stack {
                match f {
                    Frame::Seq { scope, .. }
                    | Frame::While { scope, .. }
                    | Frame::Try { scope, .. } => envs.push(*scope),
                    Frame::For { env, outer, .. } => envs.extend([*env, *outer]),
                    Frame::ForEach { items, scope, .. } => {
                        envs.push(*scope);
                        roots.extend(items.iter().cloned())
                    }
                    Frame::Label(_) => {}
                }
                if let Frame::Try {
                    pending: Some(Done::Return(v) | Done::Throw(_, Some(v))),
                    ..
                } = f
                {
                    roots.push(v.clone());
                }
            }
        }
    }

    /// Start an async call whose parameters are bound in `frame`.
    pub(super) fn start_async(
        &mut self,
        code: Rc<Program>,
        info: &syntax::FnInfo,
        frame: usize,
        d: usize,
    ) -> Result<Value> {
        let promise = self.alloc(Cell::Promise {
            result: None,
            waiting: vec![],
        })?;
        if info.inline {
            let body = info.body;
            let list: Rc<[Id]> = Rc::new([]);
            let mut k = Cont {
                code: code.clone(),
                stack: vec![Frame::Seq {
                    list,
                    idx: 0,
                    scope: frame,
                }],
                promise,
                waiting: None,
            };
            // An expression body behaves as `return <body>;`.
            let done = if let Node::Await(x) = &code.code[body] {
                let x = *x;
                if code.awaits[x] {
                    Done::Throw("SyntaxError: nested await in an arrow body".into(), None)
                } else {
                    match self.eval(&code, x, frame, d + 1) {
                        Ok(v) => {
                            k.stack.clear();
                            k.waiting = Some((body, frame));
                            return self.suspend(k, v).map(|_| Ref(promise));
                        }
                        Err(e) => self.caught(e)?,
                    }
                }
            } else if code.awaits[body] {
                Done::Throw(
                    "await is supported in an arrow body only as its whole expression".into(),
                    None,
                )
            } else {
                match self.eval(&code, body, frame, d + 1) {
                    Ok(v) => Done::Return(v),
                    Err(e) => self.caught(e)?,
                }
            };
            self.finish(promise, done)?;
            return Ok(Ref(promise));
        }
        let Node::Block(list) = &code.code[info.body] else {
            return Err("Invalid async body".into());
        };
        self.hoist(&code, info.body, frame)?;
        let k = Cont {
            code: code.clone(),
            stack: vec![Frame::Seq {
                list: list.clone().into(),
                idx: 0,
                scope: frame,
            }],
            promise,
            waiting: None,
        };
        self.drive(k, None, d)?;
        Ok(Ref(promise))
    }

    /// Turn an interpreter error into a completion, or fail the task when
    /// the error is a budget or size limit.
    fn caught(&mut self, e: String) -> Result<Done> {
        if fatal(&e) {
            return Err(e);
        }
        Ok(Done::Throw(e, self.thrown.take()))
    }

    fn flow(&mut self, r: Result<Flow>) -> Result<Done> {
        Ok(match r {
            Ok(Flow::Normal) => Done::Normal,
            Ok(Flow::Return(v)) => Done::Return(v),
            Ok(Flow::Break(l)) => Done::Break(l),
            Ok(Flow::Continue(l)) => Done::Continue(l),
            Err(e) => self.caught(e)?,
        })
    }

    fn finish(&mut self, promise: usize, done: Done) -> Result<()> {
        match done {
            Done::Throw(e, v) => {
                let v = match v {
                    Some(v) => v,
                    None => self.internal_error(&e)?,
                };
                self.resolve_once(promise, false, v)
            }
            Done::Return(v) => self.resolve_once(promise, true, v),
            _ => self.resolve_once(promise, true, Undefined),
        }
    }

    /// Wait on `value` and park the continuation until it settles.
    fn suspend(&mut self, k: Cont, value: Value) -> Result<()> {
        if self.conts.len() >= ASYNC_LIMIT {
            return Err("Async call limit".into());
        }
        let p = self.promise(true, value)?;
        let Ref(pid) = p else { unreachable!() };
        self.next_cont = self.next_cont.checked_add(1).ok_or("Async call limit")?;
        let id = self.next_cont;
        let ok = Bound(Rc::new((
            Builtin("\0resume"),
            Num(id.into()),
            vec![Bool(true)],
        )));
        let fail = Bound(Rc::new((
            Builtin("\0resume"),
            Num(id.into()),
            vec![Bool(false)],
        )));
        self.then(pid, ok, fail)?;
        self.conts.insert(id, k);
        Ok(())
    }

    /// Promise reaction: continue a parked async call.
    pub(super) fn resume(&mut self, id: Value, ok: bool, value: Value, d: usize) -> Result<()> {
        let Some(mut k) = self.conts.remove(&(id.number() as u32)) else {
            return Ok(());
        };
        let (stmt, scope) = k.waiting.take().ok_or("Invalid async state")?;
        let done = if ok {
            let code = k.code.clone();
            let r = self.complete_await(&code, stmt, scope, value, d);
            match r {
                Ok(done) => done,
                Err(e) => self.caught(e)?,
            }
        } else {
            Done::Throw(format!("Uncaught {}", self.describe(&value)), Some(value))
        };
        if k.stack.is_empty() {
            let done = match done {
                Done::Normal => Done::Return(Undefined),
                other => other,
            };
            return self.finish(k.promise, done);
        }
        self.drive(k, Some(done), d)
    }

    /// Finish the statement that awaited, now that its value is known.
    fn complete_await(
        &mut self,
        p: &Rc<Program>,
        stmt: Id,
        s: usize,
        v: Value,
        d: usize,
    ) -> Result<Done> {
        Ok(match &p.code[stmt] {
            Node::Await(_) => Done::Return(v),
            Node::Return(_) => Done::Return(v),
            Node::Expr(e) => {
                if let Node::Update(target, "=", Some(_)) = &p.code[*e] {
                    self.store(p, *target, v, s, d + 1)?;
                }
                Done::Normal
            }
            Node::Declare(kind, list) => {
                let (pat, _) = &list[0];
                self.bind(p, pat, v, s, Some(*kind), d + 1)?;
                Done::Normal
            }
            _ => return Err("Invalid async state".into()),
        })
    }

    /// The operand of a statement-level await, if the statement is one.
    fn await_operand(p: &Program, stmt: Id) -> Option<Id> {
        let operand = |e: Id| match &p.code[e] {
            Node::Await(x) if !p.awaits[*x] => Some(*x),
            _ => None,
        };
        match &p.code[stmt] {
            Node::Expr(e) => match &p.code[*e] {
                Node::Update(target, "=", Some(v)) if !p.awaits[*target] => operand(*v),
                _ => operand(*e),
            },
            Node::Return(Some(e)) => operand(*e),
            Node::Declare(_, list) if list.len() == 1 => list[0].1.and_then(operand),
            _ => None,
        }
    }

    fn label_matches(l: &Option<Text>, mine: &Option<Text>) -> bool {
        l.is_none() || l == mine
    }

    /// Run statements until the call awaits or finishes. `incoming` is the
    /// completion of the statement the top frame last started.
    fn drive(&mut self, mut k: Cont, mut incoming: Option<Done>, d: usize) -> Result<()> {
        let p = k.code.clone();
        loop {
            self.tick(d)?;
            // Deliver a completion to the top frame, or ask it what to run.
            let step = {
                let Some(top) = k.stack.last_mut() else {
                    let done = match incoming.take().unwrap_or(Done::Normal) {
                        Done::Normal | Done::Break(_) | Done::Continue(_) => {
                            Done::Return(Undefined)
                        }
                        other => other,
                    };
                    return self.finish(k.promise, done);
                };
                match incoming.take() {
                    None => match top {
                        Frame::Seq { list, idx, scope } => match list.get(*idx) {
                            Some(id) => Step::Run(*id, *scope),
                            None => Step::Done(Done::Normal),
                        },
                        Frame::While {
                            node, scope, first, ..
                        } => {
                            let (scope, node, first) = (*scope, *node, *first);
                            let (test, body, check) = match &p.code[node] {
                                Node::While(t, b) => (*t, *b, true),
                                Node::DoWhile(b, t) => (*t, *b, !first),
                                _ => unreachable!(),
                            };
                            if let Frame::While { first, .. } = top {
                                *first = false;
                            }
                            if check {
                                match self.eval(&p, test, scope, d + 1) {
                                    Ok(v) if v.truth() => Step::Run(body, scope),
                                    Ok(_) => Step::Done(Done::Normal),
                                    Err(e) => Step::Done(self.caught(e)?),
                                }
                            } else {
                                Step::Run(body, scope)
                            }
                        }
                        Frame::For {
                            node, env, first, ..
                        } => {
                            let Node::For(_, test, step, body) = &p.code[*node] else {
                                unreachable!()
                            };
                            let (test, step, body, env_now, was_first) =
                                (*test, *step, *body, *env, *first);
                            *first = false;
                            let mut fail = None;
                            if !was_first
                                && let Some(step) = step
                                && let Err(e) = self.eval(&p, step, env_now, d + 1)
                            {
                                fail = Some(self.caught(e)?);
                            }
                            match fail {
                                Some(f) => Step::Done(f),
                                None => match test {
                                    Some(t) => match self.eval(&p, t, env_now, d + 1) {
                                        Ok(v) if v.truth() => Step::Run(body, env_now),
                                        Ok(_) => Step::Done(Done::Normal),
                                        Err(e) => Step::Done(self.caught(e)?),
                                    },
                                    None => Step::Run(body, env_now),
                                },
                            }
                        }
                        Frame::ForEach {
                            node,
                            items,
                            idx,
                            scope,
                            ..
                        } => {
                            let Node::ForEach(kind, pat, _, body, _) = &p.code[*node] else {
                                unreachable!()
                            };
                            match items.get(*idx).cloned() {
                                None => Step::Done(Done::Normal),
                                Some(item) => {
                                    *idx += 1;
                                    let s = *scope;
                                    let env = if kind.is_some() {
                                        self.scope(s, false)?
                                    } else {
                                        s
                                    };
                                    match self.bind(&p, pat, item, env, *kind, d + 1) {
                                        Ok(()) => Step::Run(*body, env),
                                        Err(e) => Step::Done(self.caught(e)?),
                                    }
                                }
                            }
                        }
                        Frame::Try { node, scope, .. } => {
                            let Node::Try(body, ..) = &p.code[*node] else {
                                unreachable!()
                            };
                            Step::Run(*body, *scope)
                        }
                        Frame::Label(_) => unreachable!("a label frame always has a child"),
                    },
                    Some(done) => match top {
                        Frame::Seq { idx, .. } => match done {
                            Done::Normal => {
                                *idx += 1;
                                continue;
                            }
                            other => Step::Done(other),
                        },
                        Frame::Label(l) => match done {
                            Done::Break(Some(b)) if b == *l => Step::Done(Done::Normal),
                            other => Step::Done(other),
                        },
                        Frame::While { label, .. } | Frame::ForEach { label, .. } => match done {
                            Done::Normal => continue,
                            Done::Continue(l) if Self::label_matches(&l, label) => continue,
                            Done::Break(l) if Self::label_matches(&l, label) => {
                                Step::Done(Done::Normal)
                            }
                            other => Step::Done(other),
                        },
                        Frame::For {
                            label,
                            env,
                            outer,
                            node,
                            ..
                        } => match done {
                            Done::Normal => {
                                Self::next_iteration(self, &p, *node, env, *outer)?;
                                continue;
                            }
                            Done::Continue(l) if Self::label_matches(&l, label) => {
                                Self::next_iteration(self, &p, *node, env, *outer)?;
                                continue;
                            }
                            Done::Break(l) if Self::label_matches(&l, label) => {
                                Step::Done(Done::Normal)
                            }
                            other => Step::Done(other),
                        },
                        Frame::Try {
                            node,
                            scope,
                            phase,
                            pending,
                        } => {
                            let Node::Try(_, catch, finally) = &p.code[*node] else {
                                unreachable!()
                            };
                            let s = *scope;
                            match (*phase, done) {
                                (0, Done::Throw(e, v)) if catch.is_some() => {
                                    let (binding, handler) = catch.as_ref().unwrap();
                                    *phase = 1;
                                    let value = match v {
                                        Some(v) => v,
                                        None => self.internal_error(&e)?,
                                    };
                                    let frame = self.scope(s, false)?;
                                    if let Some(pat) = binding
                                        && let Err(e) =
                                            self.bind(&p, pat, value, frame, Some(Kind::Let), d + 1)
                                    {
                                        incoming = Some(self.caught(e)?);
                                        continue;
                                    }
                                    Step::Run(*handler, frame)
                                }
                                (0 | 1, done) if finally.is_some() => {
                                    *phase = 2;
                                    *pending = Some(done);
                                    Step::Run(finally.unwrap(), s)
                                }
                                (2, Done::Normal) => {
                                    Step::Done(pending.take().unwrap_or(Done::Normal))
                                }
                                (_, done) => Step::Done(done),
                            }
                        }
                    },
                }
            };
            match step {
                Step::Done(done) => {
                    k.stack.pop();
                    incoming = Some(done);
                }
                Step::Run(stmt, s) => {
                    if !p.awaits[stmt] {
                        let r = self.exec(&p, stmt, s, d + 1);
                        incoming = Some(self.flow(r)?);
                        continue;
                    }
                    if let Some(x) = Self::await_operand(&p, stmt) {
                        match self.eval(&p, x, s, d + 1) {
                            Ok(v) => {
                                k.waiting = Some((stmt, s));
                                return self.suspend(k, v);
                            }
                            Err(e) => {
                                incoming = Some(self.caught(e)?);
                                continue;
                            }
                        }
                    }
                    match self.push_frame(&p, stmt, s, None, &mut k.stack, d) {
                        Ok(Some(done)) => incoming = Some(done),
                        Ok(None) => {}
                        Err(e) => incoming = Some(self.caught(e)?),
                    }
                }
            }
        }
    }

    fn next_iteration(
        &mut self,
        p: &Rc<Program>,
        node: Id,
        env: &mut usize,
        outer: usize,
    ) -> Result<()> {
        let Node::For(init, ..) = &p.code[node] else {
            unreachable!()
        };
        if matches!(p.code[*init], Node::Declare(Kind::Let | Kind::Const, _)) {
            let next = self.scope(outer, false)?;
            self.scopes[next] = self.scopes[*env].clone();
            *env = next;
        }
        Ok(())
    }

    /// Enter a compound statement that contains an await. Returns a
    /// completion when the statement finished without needing a frame.
    fn push_frame(
        &mut self,
        p: &Rc<Program>,
        stmt: Id,
        s: usize,
        label: Option<Text>,
        stack: &mut Vec<Frame>,
        d: usize,
    ) -> Result<Option<Done>> {
        match &p.code[stmt] {
            Node::Block(list) => {
                let scope = if Self::block_needs_scope(p, list) {
                    let f = self.scope(s, false)?;
                    self.hoist(p, stmt, f)?;
                    f
                } else {
                    self.hoist(p, stmt, s)?;
                    s
                };
                stack.push(Frame::Seq {
                    list: list.clone().into(),
                    idx: 0,
                    scope,
                });
            }
            Node::If(test, yes, no) => {
                let branch = if self.eval(p, *test, s, d + 1)?.truth() {
                    Some(*yes)
                } else {
                    *no
                };
                match branch {
                    Some(b) => stack.push(Frame::Seq {
                        list: Rc::new([b]),
                        idx: 0,
                        scope: s,
                    }),
                    None => return Ok(Some(Done::Normal)),
                }
            }
            Node::Labeled(l, body) => {
                if matches!(
                    p.code[*body],
                    Node::While(..) | Node::DoWhile(..) | Node::For(..) | Node::ForEach(..)
                ) {
                    return self.push_frame(p, *body, s, Some(l.clone()), stack, d);
                }
                stack.push(Frame::Label(l.clone()));
                stack.push(Frame::Seq {
                    list: Rc::new([*body]),
                    idx: 0,
                    scope: s,
                });
            }
            Node::While(..) | Node::DoWhile(..) => stack.push(Frame::While {
                node: stmt,
                scope: s,
                label,
                first: true,
            }),
            Node::For(init, test, step, _) => {
                if p.awaits[*init]
                    || test.is_some_and(|t| p.awaits[t])
                    || step.is_some_and(|t| p.awaits[t])
                {
                    return Err("await is not supported in a for loop header".into());
                }
                let scoped = matches!(p.code[*init], Node::Declare(Kind::Let | Kind::Const, _));
                let env = if scoped { self.scope(s, false)? } else { s };
                self.exec(p, *init, env, d + 1)?;
                stack.push(Frame::For {
                    node: stmt,
                    env,
                    outer: s,
                    label,
                    first: true,
                });
            }
            Node::ForEach(_, _, object, _, of) => {
                if p.awaits[*object] {
                    return Err("await is not supported in a loop header".into());
                }
                let obj = self.eval(p, *object, s, d + 1)?;
                let items = if *of {
                    self.iterate(&obj)?
                } else {
                    match &obj {
                        Ref(id) => self.enumerable(*id)?.into_iter().map(Str).collect(),
                        Str(t) => (0..t.encode_utf16().count())
                            .map(|i| Str(i.to_string().into()))
                            .collect(),
                        _ => vec![],
                    }
                };
                stack.push(Frame::ForEach {
                    node: stmt,
                    items: items.into(),
                    idx: 0,
                    scope: s,
                    label,
                });
            }
            Node::Try(..) => stack.push(Frame::Try {
                node: stmt,
                scope: s,
                phase: 0,
                pending: None,
            }),
            _ => {
                return Err(
                    "await is supported as a statement, a declaration initializer, an assignment or a return value"
                        .into(),
                );
            }
        }
        Ok(None)
    }
}
