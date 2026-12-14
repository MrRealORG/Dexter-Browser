# Security and privacy plan

[Project home](../README.md) · [Engine](../engine/README.md) · [Browser](../browser/README.md)

This is a design checklist. No sandbox, networking, security audit or vulnerability reporting channel exists in the documentation baseline. Avoid using experimental builds for real accounts or sensitive activity.

## Source handoff

For each [independent review](../handoff/README.md), check the archive paths, build scripts, dependency sources and required privileges before running commands in a disposable workspace. Keep credentials and personal data out of that workspace. Test with supplied or newly created local fixtures. A file path supplied by the reviewer authorizes reading that input only. Do not follow embedded paths or URLs during the parser milestone.

## Exposure by stage

| Stage | What to allow | Checks before expanding |
| --- | --- | --- |
| Engine 0.1.0 | Explicitly selected local test fixtures, inert text and embedded CSS | No remote loads, page scripts, automatic local file discovery or persistent profile. Limit input, nesting, dimensions, memory and work |
| Controlled networking | Test origins with isolated profiles | Use maintained TLS and URL implementations, retain certificate checks, enforce origin boundaries and restrict file access |
| Remote pages | Untrusted content in restricted processes | Review sandboxing, process separation, message validation, permission enforcement, budget limits and crash containment |
| Browser features | Downloads, storage, extensions, media and privileged tools as individually reviewed | Confirm least privilege, visible prompts, revocation, safe paths and isolation between tabs and profiles |
| Public release | Signed and versioned distribution with a tested recovery path | Decide update authenticity, rollback handling, dependency review, private reporting contact and response ownership |

## Design rules

- Assume content, redirects, filenames, fonts, media, IPC messages and extensions can be malformed. Validate at each boundary. Keep the trusted UI and sensitive profile services out of content processes.
- Prefer safe Rust. Document the invariants of any necessary unsafe block and the call boundary to platform code. Keep native dependencies reviewable. Rust alone does not enforce site isolation.
- Bound recursion, allocations, image sizes, task queues and execution time. A failing page should release resources and leave the browser responsive.
- Keep cookies and site storage scoped appropriately. Keep private sessions separate and explain any files the user explicitly saves. Store future credentials through reviewed platform facilities.
- Never run downloads automatically. Show the origin and destination, handle file name conflicts safely and verify that resumed data belongs to the same resource.
- Disable unsolicited telemetry. Keep detailed traces local by default. Exclude credentials, account identifiers, browsing history, query strings and page bodies from shared diagnostics.

## Before a live compatibility study

Use disposable restricted environments with no access to private networks, cloud metadata, host credentials or other workers' profiles. Limit time, memory, transfer and storage. Review allowed destinations and redirection policy. Test worker cleanup on crashes and timeouts. Follow the [study policy](../testing/README.md) and stop the campaign if isolation fails.

## Handling a suspected issue

Record the affected revision, environment and smallest harmless reproduction. Use a private maintainer channel when available. Keep sensitive details and real user data out of public issues. Add a regression test and document affected versions after review. A public contact and disclosure process remain open decisions.
