# Contributing to Dexter

[Project home](../README.md) · [Task board](../roadmap/README.md) · [Agent handoff](../AGENTS.md)

The project contains documentation and proposed checks. Read the [first assignment](../START-HERE.md) before starting implementation. Anyone continuing the work can start with the board. The public source license and external contribution process are still undecided.

## What works today

Open the root README in a Markdown viewer. Follow its links to the task board and test plan. You can review the acceptance page, verify the layout calculations and refine a task without a Rust toolchain. There is no build or install command yet.

## First code contribution

D01 should create a small Cargo workspace containing a Rust engine library and a headless test entry point. Keep the first test independent of networks, a display server and a GPU. Document the toolchain, workspace layout and exact invocation here after verifying them. A native demo belongs to D07.

Use stable Rust with Cargo, rustfmt and Clippy as a starting proposal. On Windows record which linker and SDK the build actually uses. Keep the ability to run engine tests without the desktop host. If a test requires a font, provide deterministic metrics or a fixture whose license permits the intended use.

## Checks to introduce with the workspace

These commands are proposed for the workspace root **after D01 creates a Cargo manifest**. They have not been run in this baseline.

```sh
cargo fmt --all -- --check
cargo build --workspace --locked
cargo check --workspace --all-targets --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Create and include Cargo.lock before running locked commands. After any dependencies are available locally, run `cargo test --workspace --offline --locked` twice and confirm the smoke test actually ran. Record missing tools or uncached dependencies as setup failures. Document the actual test name and result. For changes to native presentation, report the operating system used for the visual check.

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
