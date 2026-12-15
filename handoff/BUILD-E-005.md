# Dexter E-005 · Builder handoff

E-005 widens the local scripting track: regular expressions, getters and setters, and CSS selector queries. It is cross-compiled and needs independent Windows QA. Start with the packaged Check-Dexter.cmd, then samples/selectors.html (Run JS, click stories, use the filters), samples/events.html and the Orbit kit. Keep remote scripts disabled. [Previous build](BUILD-E-004.md) · [Test log](evidence/E-005.log).

## Changes

- **Regular expressions.** crates/dexter-js/src/regex.rs is a new backtracking engine over UTF-16 code units. Patterns compile to an instruction list and match with an explicit backtrack stack, so only lookaround recurses and the syntax depth guard bounds it. It supports flags d, g, i, m, s, u and y, classes and ranges, \d \w \s \b and negations, greedy and lazy quantifiers including {n,m}, capturing, non-capturing and named groups, back references (numbered and \k<name>), lookahead, lookbehind, Annex B literal braces and octal fallbacks, per-iteration capture reset and empty-loop progress checks. Each search has a 400,000 step budget and a 4,096 instruction program limit; exceeding them is a fatal "limit" error, never catchable, so a catastrophic pattern ends the task instead of hanging the window. regexp.rs adds RegExp objects (literals and the constructor, source, flags, lastIndex, test, exec, toString) and the pattern forms of match, matchAll, search, replace, replaceAll and split with $1, $<name>, $&, $`, $' and $$ substitutions or a replacer function. Arrays can now carry named properties, so match results have index, input and groups. The lexer decides between division and a regular expression from the previous token.
- **Getters and setters.** Object literals and classes accept get and set members, static and computed included, with super access. Reads and writes along the prototype chain call them; a write to a getter-only property throws TypeError. Spread, Object.assign, Object.values, Object.entries and JSON.stringify read through getters. console.log shows [Getter], [Setter], [Getter/Setter], class instance names and null-prototype objects as Node does. Accessor recursion stops at the evaluation depth limit.
- **Selectors.** crates/dexter-js/src/select.rs parses selector lists with type, universal, #id, .class and attribute selectors ([a], =, ~=, |=, ^=, $=, *=, i flag) and descendant and child combinators. querySelector, querySelectorAll, matches and closest work on the document and on elements; getAttribute, hasAttribute, tagName and localName read registered attributes. Invalid or unsupported selectors (pseudo-classes, sibling combinators) throw SyntaxError. The host now registers every element with an id, then elements with a class, name or data attribute under keys scripts cannot name, while room remains in the 256 element budget. Clicks target the nearest registered element, so event.target is now the innermost such element, as in browsers. A child combinator matches only when the registered ancestor is the DOM parent.
- **Sample.** fixtures/selectors.html is a reading list built from querySelectorAll, closest, data attributes, a class with accessors and regular expressions.

No new dependencies. Vendor tree and Cargo.lock unchanged. Remote scripts stay disabled; the HTTPS reader still has no script entry point. Scripts still change only text leaves and class attributes.

## Results

Linux aarch64 builder (rustc 1.100.1, Node 22.23.5): 322 default tests pass (E-004: 310) with the loopback TLS test passing separately, 339 of 339 compared scripts match Node (E-004: 311; 28 new regex, accessor and display cases), and host and Windows target Clippy checks pass. Orbit kit child peak RSS 15,992 KiB after 1,000 clicks. tools/bench.py: 13.1 to 14.2 ms median from process start to written frame on static samples, 16.1 ms for the scripted Orbit demo, 10.5 to 12.4 MiB peak RSS. The unsigned Windows x64 GNU executable is 4,025,344 bytes (E-004: 3,898,880) with SHA-256 d3ef36eff3e024b7a8b25ec0d0b3549a03c9bc472463ed25f63000dfb04a7e2e.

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

GitHub Actions run 49425108444 (pull request #3, windows-latest, MSVC) at commit 6429bdd passed every step: format, Clippy, release tests, Node comparison, the portable desktop build and the window self-test. Squash-merged to main as 2b09637.

## Not verified on a physical Windows PC

The selectors sample, click targeting of elements without ids and keyboard focus on them have builder tests and the windows-latest self-test only.

## Known gaps

Private class members, Object.defineProperty, generators, async functions, modules, Symbol, Date and sparse arrays are absent. Selectors have no pseudo-classes or sibling combinators, see only registered elements, and attributes are read-only. Unicode property escapes (\p{…}) and case folding beyond simple one-to-one mappings are not implemented in regular expressions. Find matches within one text run. History is per window and in memory; there are no tabs.
