# Start here · Dexter Engine

**First handoff** · Build D01–D03 and return a source ZIP for independent testing. The first result is a working Rust library that reads local HTML and exposes a document tree. A graphical window comes at D07.

If the owner has assigned a different task or sent a defect report, follow that assignment first. Resume the latest source and carry forward unresolved findings. The task board describes the current project. Research files preserve earlier snapshots.

## Message for the implementation agent

> You are Dexter's implementation agent. Work inside the Dexter-Browser project folder. Read AGENTS.md, roadmap/README.md, engine/README.md and testing/README.md. Check the files before deciding what is missing. Use stable Rust to build the independent engine. Start with D01, then D02 and D03 in dependency order. Make the checks pass on a clean build. Return the full source tree, lockfile, fixtures, exact commands and a completed handoff/BUILD.md for independent testing. Include a runnable example that accepts an arbitrary local HTML fixture and shows the resulting tree. Keep page scripts inert and network access disabled. Do not embed an existing browser engine or hard-code expected pages. Leave unfinished work visible. The owner coordinates publication. Send the source back for review before advancing to the next batch unless the owner explicitly assigns more work.

## First delivery checklist

| Step | Deliverable | How the reviewer checks it |
| --- | --- | --- |
| D01 | Workspace manifest, engine library, lockfile and a small offline smoke test | Build and repeat the test on a clean checkout with no display or GPU |
| D02 | Standards-mode page, no-doctype variant, long page and expected values in a separate file | Inspect the inputs and expected line breaks at 128, 240, 247 and 248 CSS pixels. Layout itself comes at D05 |
| D03 | HTML subset parser, public document inspection and a small example or command-line tool | Parse unseen input, inspect nesting and attributes, test malformed input and limits, then confirm a valid document still works |
| Return | Complete source ZIP with [builder notes](handoff/BUILD.md) | Rebuild in a new directory using the submitted commands and compare actual behavior with the claims |

A practical example interface would be `cargo run --offline --locked -p dexter-engine --example inspect -- fixtures/article.html`. This command is a proposal for the builder. Record the **actual tested command**, package name and path in the return notes. The starting package contains no engine executable.

## Who does what

- **Builder** writes engine code, adds tests, runs local checks, fixes defects and returns a new source snapshot. Keep each task identifiable even if several are delivered together.
- **Independent tester** rebuilds that exact snapshot, runs its tests and additional cases, checks claims and returns a [test report](testing/reports/README.md). Leave implementation fixes to the builder.
- **Owner** passes the complete source and report between the two roles and decides which revision is accepted. A new builder receives the latest source and any open findings together.

For subsequent deliveries, see [the build and review cycle](handoff/README.md). For the full design, see [the project overview](README.md). The [three research reviews](research/README.md) are background material. Their experiments are separate from the engine.
