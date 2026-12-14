# Working on Dexter

Scope covers this project tree. Follow the current user request and any more specific instructions for the area being changed. Treat this file as a handoff for human and AI contributors.

## Roles

Read [START-HERE.md](START-HERE.md) and the [exchange procedure](handoff/README.md). The builder owns implementation, regression tests and fixes. The independent tester works on a clean copy, preserves the submitted source and returns a separate report with reproducible cases. The owner selects the accepted revision. A test-only assignment ends with evidence and open findings.

## Start a session

1. Read the [overview](README.md), [decisions](decisions/README.md) and [task board](roadmap/README.md). Check the actual files and any local changes. Preserve work already in progress.
2. Read the README for the subsystem you will touch and the [test plan](testing/README.md). Check the latest handoff below. If the code and notes disagree, reproduce the behavior before editing the notes.
3. When implementing, take the first ready task that fits the request. For a fresh copy that is **D01**. If the user requests only planning, review or documentation, stay within that scope.
4. If several contributors share a checkout, claim the row with your name and date, agree on shared interfaces first and avoid overlapping edits. Recheck the board before writing it back. One contributor should handle shared Cargo files at a time.

## Protect the design

- Keep the rendering pipeline independent. No hidden browser fallback, screenshot substitution, fixed page coordinates or special cases for the demo text. Reference browsers belong only in comparison tests.
- Keep platform calls in adapters. Keep HTML, style, layout and CPU paint usable without a display. Establish correctness before adding caches, threads or GPU paths.
- For 0.1.0, accept local test data only. Do not add network access, JavaScript execution or a profile store as part of the renderer milestone.
- Document new dependencies, unsafe boundaries and performance trade-offs. Do not implement custom cryptography. Read the [security plan](security/README.md) before widening input or permissions.
- Never claim a Windows run from a Linux build, a speedup from one sample, or site compatibility from a successful HTTP response. Separate observed results from targets.
- No public publishing, VPS crawl or release is part of the initial tasks. Never commit personal profiles, tokens or raw browsing data.

## Finish a builder session

Use the [checks appropriate to the change](contributing/README.md). Update task status with concrete evidence. If a necessary check cannot run, record what remains unverified. Update the relevant README when supported behavior changes. Keep the latest handoff concise and carry forward unresolved issues.

### Latest handoff

2026-12-15 · Builder · Dexter-E-003. Language, DOM events and damage repaint on the local scripting track. See [build evidence](handoff/BUILD.md), [runtime coverage](crates/dexter-js/README.md) and [security scope](security/README.md). Builder checks pass on Linux aarch64 with 297 tests plus the loopback TLS test and 311 Node-matched scripts. Windows CI run 49419815991 passed the same tests and the window self-test. Review keyboard events and samples/events.html on Windows before extending further. Keep remote execution disabled, new pages isolated from previous script state and the renderer independent. D07 native review and D08 measurements remain open.

### Handoff template

Builders should replace the latest record above at the end of substantive work. Use a commit identifier if one exists.

```text
Date / contributor / revision
Task ID and status
Changed paths and behavior
Commands run, platform and observed results
Checks skipped or failing, with reasons
Decision changes or blockers
Next ready task and first concrete action
```

Keep the task board authoritative for status. The handoff explains the most recent change.
