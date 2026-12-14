# Contributing to Dexter

[Project home](../README.md) · [Task board](../roadmap/README.md) · [Agent handoff](../AGENTS.md)

The project contains documentation, the engine library (D01–D06) and its checks. Read the [current assignment](../START-HERE.md) before starting implementation. Anyone continuing the work can start with the board. The public source license and external contribution process are still undecided.

## What works today

The engine library builds and tests offline on stable Rust, with no display, GPU, fonts or network. See [build notes](../handoff/BUILD.md) for the tested toolchain and remaining platform checks.

## Toolchain and workspace layout

- Install stable Rust with rustfmt and Clippy, for example `rustup toolchain install stable --profile minimal -c rustfmt -c clippy`. `rust-toolchain.toml` selects stable automatically. The declared minimum is Rust 1.88, and edition 2024 is used. Linking needs the platform's normal C linker, such as `cc` on Linux or MSVC on Windows. The desktop TLS dependency also needs a C compiler.
- `Cargo.toml` (workspace root) → `crates/dexter-engine` (package `dexter-engine`, library `dexter_engine`, no dependencies). Fixtures are in `fixtures/` and developer aids in `tools/`.
- The engine and JavaScript interpreter have no third-party dependencies. From a fresh Git checkout, run `cargo fetch --locked` once for the desktop host before running offline checks.

## Workspace checks

Run from the project root:

```sh
cargo fmt --all -- --check
cargo build --workspace --offline --locked
cargo check --workspace --all-targets --offline --locked
cargo clippy --workspace --all-targets --offline --locked -- -D warnings
cargo test --workspace --offline --locked
cargo test --offline --locked -p dexter-engine --test d01_smoke   # headless smoke test (run twice)
cargo run --offline --locked -p dexter-engine --example inspect -- fixtures/article.html
```

Optional longer fuzzing: `DEXTER_FUZZ_ITERS=200000 cargo test --release --offline --locked -p dexter-engine --test d03_robustness`.

Named character references (Python 3 standard library only): `python3 tools/gen_entities.py --check` confirms `src/entities.rs` matches the pinned WHATWG table, and after `cargo build --offline --locked --example inspect`, `python3 tools/sweep_named_refs.py` decodes all 2,231 names through `inspect` in text and attributes against Python's `html.entities` as an independent oracle.

For changes to native presentation, report the operating system used for the visual check. On Windows, record which linker and SDK the build actually uses. Keep engine tests runnable without the desktop host. If a test requires a font, provide deterministic metrics or a fixture whose license permits the intended use.

### Dependency policy

The engine currently has none. The native host uses the Windows-only bindings listed in the [delivery notes](../handoff/BUILD.md). Preserve vendored checksums and licenses. Before adding one, record its purpose, the alternatives, its license, any native code and the expected build or binary-size impact in `engine/README.md`, and update `Cargo.lock`.

## Return a build

Follow the [source ZIP checklist](../handoff/README.md). Include [completed return notes](../handoff/BUILD.md) and any prior finding IDs. Check the archive in a fresh directory before handing it over. Mark submitted work Review on the board. Keep independent verification separate from local results.

## Review checklist

- Keep the patch focused on one board task or a documented defect. Describe how to reproduce the old and new behavior.
- Give each supported behavior a small test. Include a failure or boundary case. For rendering changes, distinguish scene geometry from pixel output.
- For dependency changes, record purpose, alternatives, license, native code and expected build or binary-size impact. Keep code review practical by avoiding unused scaffolding.
- For performance changes, include measurements and correctness checks from the [performance plan](../performance/README.md). State what was left unmeasured.
- For documentation-only changes, follow relative links from a clean copy, verify examples, and keep claims synchronized with the implementation.
- Use the [security process](../security/README.md) for sensitive findings. Remove credentials and browsing data from reports.

## Suggested change description

```text
Task or issue
User-visible change
Reason and trade-offs
Paths and interfaces affected
Reproduction steps
Tests and results, including platform
Remaining limitations and next task
```

Update the board, subsystem README and handoff when behavior or task status changes. If code exists later, replace outdated setup guidance with commands verified against that revision.
