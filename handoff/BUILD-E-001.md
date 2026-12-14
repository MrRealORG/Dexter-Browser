# Dexter E-001 · Local JavaScript preview

2026-12-15 · Builder handoff · Windows x64 review pending

Based on [D-001](BUILD-D-001.md), source archive SHA-256 `d040167368a589d2a56550aaa2af2b98eb9c9f5bce21570ba74610f38258a17b`. No new third-party packages. The new [Rust interpreter](../crates/dexter-js/README.md) runs the embedded Meteor watch page. Local files require Run JS each time they load. The HTTPS reader remains separate and script-free.

## Changes and review points

- The parser produces indexed syntax nodes. Runtime tests cover precedence, closures, malformed input, rollback, recursion and work limits, delayed callbacks and cancellation. Check differences from ECMAScript before adding features.
- The browser binds IDs to document-scoped handles. It filters script types and skips template content. Direct button clicks use layout fragments and border rectangles with scroll and toolbar offsets. Button labels now render. Literal DOM edits are validated together before mutation. A changed batch drops the stale frame, layout and display list. Identical content avoids a repaint. There is no partial damage tracker yet.
- Win32 SetTimer and KillTimer calls stay in native.rs. The host uses WM_TIMER messages without passing callback pointers and rechecks the deadline for the current page. Minimizing suppresses scheduling. The offline self-test now also sends a click to the demo button and checks the result.
- Every navigation discards the previous scripting session on success. The local interpreter has no access to the HTTPS helper and cannot initiate requests. It runs on the UI thread with explicit budgets. This build is unsigned and lacks a sandbox.

## Reproduction

Builder machine ran Linux x86-64, rustc 1.100.1, with a MinGW-w64 cross linker and Windows GNU Rust target. Retain vendor and the Cargo source configuration. Native Windows builds need a C toolchain for the existing ring dependency. Use the installed Windows target instead of cross flags when appropriate.

    cargo fmt --all -- --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo clippy --workspace --all-targets --offline --locked --target x86_64-pc-windows-gnu -- -D warnings
    cargo test --workspace --release --offline --locked
    python3 tools/test_https.py
    cargo build --profile desktop --offline --locked --target x86_64-pc-windows-gnu -p dexter-window

[Builder log](evidence/E-001.log) records 260 passing default tests and one intentionally skipped TLS integration test. The separate loopback TLS run passed, giving 261 passes overall. Both Clippy checks and formatting passed. The packaged GUI binary is 3,407,360 bytes. SHA-256 is `da24ba0999cf4041bd39142cac395f97de72fc41a2841627d31548c634c6903e`.

Headless Linux checks use real engine layout to locate the named button centers. Each @ argument advances to an absolute millisecond value and dispatches at most one due task. The two commands should print 5 recorded meteors and 8 seconds left respectively.

    cargo run --release --offline --locked -p dexter-window -- --demo meteor.png record record record record record
    cargo run --release --offline --locked -p dexter-window -- --local-js fixtures/timer.html timer.png toggle @3000 @5000

## Independent review needed

Follow [START-HERE](../START-HERE.md). Native Windows startup, mouse routing, WM_TIMER behavior, target hardware memory and CPU, public sites and ECMAScript compliance remain unverified. No public deployment or repository push. Keep the source unchanged during independent QA and report each failing input, expected result, observed result, platform and reproduction. Next priority is a small language conformance corpus and Windows input and idle checks before adding more syntax.
