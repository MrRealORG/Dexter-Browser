# Decisions and open questions

[Project home](../README.md) · [Roadmap](../roadmap/README.md) · [Agent instructions](../AGENTS.md)

This is the planning record as of 2026-12-14. A working direction guides implementation. A proposal can change with evidence. An open decision has no assumed answer.

## How proposals become decisions

The [research reviews](../research/README.md) record possible approaches and their limitations. To adopt one, record the workload, correct reference output, competing design, measured cost and relevant platform. Keep the prior path available for verification while optimizing. The [review process](../handoff/README.md) separates builder results from independent evidence.

## Working direction

| ID | Decision | Reason |
| --- | --- | --- |
| A01 | Use Dexter Browser for the desktop product and Dexter Engine for the underlying engine | Keep the project recognizable across user and developer documentation |
| A02 | Build the engine first with a minimal test host | Debug rendering without also maintaining tabs, profiles and a large UI |
| A03 | Write an independent Rust core, including HTML, style, layout, paint and ultimately JavaScript | Owning these stages lets us inspect and improve their behavior on older hardware |
| A04 | Start with local pages and CPU rendering, then add optional GPU and Auto modes | Retain a usable path without a dedicated GPU and compare outputs between backends |
| A05 | Optimize for a third-generation i3 and 6 GB RAM, with Windows x64 as the initial target | Make decisions against a concrete low-end machine |
| A06 | Pursue broad web compatibility, with local regressions and a later staged VPS study | A site count alone cannot explain whether important features work |
| A07 | Plan to open-source the project and publish reproducible measurements | Others should be able to inspect implementation choices and reproduce claims |
| A08 | Use public generations such as Dexter 1 and Dexter 2, plus precise engineering versions | Users get memorable names while maintainers can identify specific fixes |

## What “independent Rust engine” means

Write the core web algorithms in Rust. The browser must render through Dexter. External engines can be used in tests as references. They must never silently take over unsupported content.

Focused dependencies are candidates for platform windows, text shaping, image decoding, TLS, cryptography and other specialized tasks. Prefer maintained Rust libraries where practical. Record any native dependency, including transitive code, before making purity or size claims. A Rust core can call an operating system API. The phrase “every byte is Rust” would require much stronger evidence.

## Proposals still subject to evidence

- The 0.1.0 engine milestone, initial module boundaries, test dimensions and sequence of tasks are a starting plan. Revise the implementation details when a test or constraint warrants it.
- Future browser releases could use Dexter Preview for early builds, Dexter Nightly for development snapshots and Dexter 1 for the first stable generation. For example, 1.0.0 and 1.0.1 would both display Dexter 1, with the full version available in About and diagnostics.
- Keep desktop branding compact. A public project page can use the full phrase “Dexter Browser” and accurately describe an independent Rust engine for older PCs. Publish actual screenshots, supported features, known limitations, release notes and measured results. No ranking or popularity is promised.

## Open decisions

| Question | When it matters |
| --- | --- |
| Which open-source license, copyright holder and contribution terms? | Before inviting external contributions or distributing the project |
| Are the name, domain, package names and accounts available? | Before a public identity or branding investment. Similar browser-related software already uses Dexter, so the name is provisional |
| Which Windows versions, toolchain and window or font libraries? | Choose the minimum for the first native demo, then document what was tested |
| Which graphics API and fallback thresholds? | After the CPU reference and target-machine measurements |
| Which JavaScript architecture, sandbox, process model and storage policies? | Before implementing active remote content |
| Which permitted site corpus, VPS resources and cost limits? | Before scheduling the first live compatibility campaign |
| Which performance budgets and compatibility criteria define Dexter 1? | After representative measurements, before announcing a stable release |

When changing a decision, record its ID, date, new direction, evidence and affected documents. Preserve superseded reasoning briefly so the next contributor understands the change.
