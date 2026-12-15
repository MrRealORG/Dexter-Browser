# Dexter E-006 · Builder handoff

E-006 adds async functions and await to the local scripting track. It is cross-compiled and needs independent Windows QA. Start with the packaged Check-Dexter.cmd, then samples/selectors.html, samples/events.html, samples/timer.html and the Orbit kit. Keep remote scripts disabled. [Previous build](BUILD-E-005.md) · [Test log](evidence/E-006.log).

## Changes

- **Async functions.** The parser accepts `async function` declarations and expressions, async arrows with one bare parameter or a parameter list, and async methods in object literals and classes, static included. `await` is an operator only inside an async body, so `await` stays an ordinary name elsewhere. Program records which statements contain an await, not counting nested functions.
- **Explicit statement stack.** crates/dexter-js/src/asyncfn.rs runs an async body on frames for blocks, labels, while, do/while, for, for-of, for-in and try/catch/finally. Statements without await go through the ordinary interpreter. An await may stand as a whole expression statement, a declaration initializer (destructuring included), the right side of a plain assignment or a return value; the call parks as a continuation and a promise reaction resumes it, in the same task or a later timer task. Per-iteration let bindings, labelled break and continue, catch bindings and finally completions follow the language rules. Thrown errors reject the call's promise; step, depth and size limits still end the task. Parked continuations are garbage-collection roots, and at most 64 may wait at once. An await inside a larger expression (for example a call argument) or a loop header rejects the promise with a message naming the supported positions.
- **console.log as a value.** `promise.then(console.log)` and similar now work.
- **Tests.** tests.rs covers resumption across three timer tasks with DOM edits, unsupported positions, many concurrent calls and the parked-call limit. The window host test drives an async countdown through real timers. The Node corpus gains 17 async cases covering ordering against other microtasks, loops, labels, try/finally, class and object methods, Promise.all and race.

No new dependencies. Vendor tree and Cargo.lock unchanged. Remote scripts stay disabled; the HTTPS reader still has no script entry point.

## Results

Linux aarch64 builder (rustc 1.100.1, Node 22.23.5): 325 default tests pass (E-005: 322) with the loopback TLS test passing separately, 356 of 356 compared scripts match Node (E-005: 339), and host and Windows target Clippy checks pass. Orbit kit child peak RSS 16,000 KiB after 1,000 clicks. tools/bench.py: 12.9 to 14.1 ms median from process start to written frame on static samples, 16.1 ms for the scripted Orbit demo, 10.4 to 12.3 MiB peak RSS. The unsigned Windows x64 GNU executable is 4,076,032 bytes (E-005: 4,025,344) with SHA-256 56ad333ec8c9b91f6d433336f66688c2e32c6145afc52e117897a64d092b32ed.

    cargo fetch --locked
    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo clippy --workspace --all-targets --offline --locked --target x86_64-pc-windows-gnu -- -D warnings
    cargo test --workspace --release --offline --locked
    python3 tools/test_https.py
    python3 tools/compare_js.py
    cargo build --release --offline --locked -p dexter-window
    python3 tools/repeat_orbit.py target/release/dexter-window
    python3 tools/bench.py target/release/dexter-window
    cargo build --profile desktop --offline --locked -p dexter-window --target x86_64-pc-windows-gnu

## Native Windows CI

See the windows workflow run on the e-006 pull request.

## Not verified on a physical Windows PC

Async timers driving repaints have builder tests and the windows-latest self-test only.

## Known gaps

Await inside larger expressions, in loop headers and at the top level of a script is not supported. Generators, private class members, Object.defineProperty, modules, Symbol, Date and sparse arrays are absent. Selectors have no pseudo-classes or sibling combinators. There are no tabs yet; per-tab memory work did not start this round. Find matches within one text run. History is per window and in memory.
