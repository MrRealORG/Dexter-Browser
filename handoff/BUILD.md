# Builder return notes

**Template · No engine code has been submitted yet.** Replace the template text for each delivery. Attach this completed file inside the project folder.

| Field | Builder fills in |
| --- | --- |
| Delivery ID and date | |
| Exact base commit or incoming archive | |
| Branch and submitted commit, if any | |
| Assigned tasks and review status | |
| Fixed findings and remaining IDs | |
| Supported behavior and explicit gaps | |
| OS, architecture, rustc -Vv and cargo -V | |
| Dependency setup, new build scripts and native requirements | |
| Changed paths and why | |

## Reproduce from the project root

List the exact setup, clean build, smoke test, full tests and run commands. Include a local example input path, how to supply a different file, and what output to expect. Identify any display, font or network requirements for setup. Record how to run headless without them.

| Command or check | Expected behavior | Actual result and exit code | Evidence or reason skipped |
| --- | --- | --- | --- |
| Format and lint | | | |
| Workspace build | | | |
| Offline smoke test twice | | | |
| Tests with names and counts | | | |
| Example on a changed input | | | |
| Negative or boundary case | | | |
| Platform-specific tests | | | |

## Handoff

Describe the most useful independent check, remaining limitations, and the next task. Give performance results only with a workload, hardware, build profile, units and sample count. Include short redacted logs or paths to evidence. Supply a final archive checksum separately if available, since a file inside a ZIP cannot record its own final archive checksum.
