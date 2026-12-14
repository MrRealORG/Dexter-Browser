# Build, test, fix and retest

[Start here](../START-HERE.md) · [Task board](../roadmap/README.md) · [Build notes](BUILD.md) · [Test report template](../testing/reports/README.md)

The owner moves a complete source snapshot between the implementation agent and the independent tester. They may share a repository or exchange ZIPs. Keep the same rules in both cases.

## Suggested batches

| Batch | Builder produces | Tester checks |
| --- | --- | --- |
| A · D01–D03 | Offline workspace, fixtures and parser | Inspect the document tree, validate limits and repeat parsing without network access |
| B · D04–D06 | Embedded CSS, layout, text runs, display list and CPU frame | Compare independent expectations at four widths, verify clipping, scroll bounds, changed content and repeatability |
| C · D07 | Minimal Windows x64 host using the same engine | Verify resizing, scrolling, idle, recovery and close on an actual Windows desktop. Keep headless checks runnable separately |
| D · D08 | Reproducible baseline and limitations | Repeat equivalent work, record hardware, compare frames and label untested platforms |

These are suggested exchange points. A smaller working submission is useful when a batch is blocked. Identify its last successful task. Do not label partial work as the complete milestone.

## Builder procedure

1. Confirm the latest base commit or incoming ZIP name and SHA-256 when available. Check existing edits and open defect IDs. Keep the previous source copy intact.
2. Implement the assigned tasks. Each bug fix should have a small regression case. Record any unavoidable dependency, native library, platform or toolchain requirement.
3. Run the [contributor checks](../contributing/README.md) from the workspace root. Repeat the smoke test from a clean extraction. Report failures or missing prerequisites without rewriting expectations to obtain a pass.
4. Mark implemented tasks **Review** on the board. Fill in [BUILD.md](BUILD.md) with actual commands and results. Give every return a new ID, for example `Dexter-A-001`, then `Dexter-A-002` for the first correction.
5. Return the complete current project folder as a source ZIP, or supply a precise Git commit if authorized. Do not auto-publish a release or change repository settings.

### What goes in the return ZIP

Include all source and manifests, Cargo.lock, fixtures, expected outputs, required assets and licenses, project docs, tests, configuration, relevant build scripts and completed build notes. Put Cargo.toml in the project root. Include an example command that works on files other than the supplied examples.

Leave out target directories, .git history, editor state, binary downloads, caches, private keys, personal profiles, unrelated research archives and credential-bearing logs. If dependencies require initial downloading, give their setup steps and lockfile. Offline operation of the engine and dependency installation are separate concerns. An executable alone cannot support independent source review.

## Independent review

- Identify the exact snapshot. Review its build scripts and dependencies before executing anything. Use an isolated scratch copy with no personal credentials. Preserve the original source and supplied expectations.
- Reproduce documented commands, then vary the input. Include passing and failing cases. Record toolchain, platform, exit status, failing output, resource observations and anything untested.
- Use [the report form](../testing/reports/README.md). Return the report and small, non-sensitive reproductions. Additional QA fixtures belong in the review package. Do not patch production code or silently adjust acceptance criteria.
- A Linux pass covers the tested Linux behavior. A Windows cross-build alone cannot verify presentation, drivers, interactions or target-PC performance. Keep such claims unverified until actually observed.

## Fix loop

The owner sends the same source snapshot and report to the builder. The builder reproduces each finding, adds a regression case, fixes the implementation and notes the finding IDs in the next BUILD.md. The tester reruns the original reproductions, the relevant neighboring cases and the previous passing suite. A closed finding needs evidence tied to the revised snapshot.

For a change of builder, pass the latest source, last independent report and any unresolved reproductions. Keep the same identifiers. Return to the original project ZIP only if intentionally starting over.
