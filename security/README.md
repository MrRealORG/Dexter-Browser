# Security and privacy plan

[Project home](../README.md) · [Engine](../engine/README.md) · [Browser](../browser/README.md)

## E-002 local script boundary, extended in E-003

Only the included demo runs automatically. Opening HTML from disk leaves scripts inert until an explicit Run JS command. Use only files you wrote or trust. Inline classic scripts can change literal text and classes of registered elements, receive clicks, keydown and submit events, log a line and schedule bounded timers. E-003 widens the language and event surface but adds no host capability: no network, storage, file, clipboard, navigation or native binding. Keyboard events reach script only while a local session runs, and never from the address field. Script errors are catchable, but budget errors always end the task and roll it back. They have no network, storage, host file or native-call bindings. Script code runs in the application process. Limits reduce runaway work but do not isolate hostile code. Local navigation and returning to the reader drop the scripting session. See [limits](../crates/dexter-js/README.md).

## D-001 HTTPS reader boundary retained in E-003

The hosted reader is separate from the original offline milestone. Only use trusted public HTML. The helper runs with the user's privileges. It is a separate process for fault containment, not a sandbox. Avoid sensitive URLs, personal files, sign-ins, banking, unknown links and untrusted documents.

- One explicit navigation fetches one document and up to four followed redirects. Credentials, IP literals, nonstandard ports and non-HTTPS schemes are rejected. The connection resolver filters out local and reserved addresses. This has not undergone a security audit. No automatic subresources, scripts, forms or downloads.
- The worker uses rustls with bundled public roots. Direct DNS and HTTPS are required. No custom proxy, credential manager, certificate overrides or cookies. A request has a nominal 20-second network budget, 3 MiB decoded input limit and 60,000-node parse budget. The timeout is not a hard process watchdog.
- The helper emits simplified escaped HTML over pipes and exits. The parent checks lengths and renders a new document. The remote author stylesheet is discarded. One in-memory list holds up to 32 prior URLs. It is cleared when returning to local documents. Loading a local document discards a pending result but does not forcibly kill the outstanding request.
- No persistent browsing database. URLs may be visible in the address field, OS or diagnostics. No secrets. This is not general-purpose safe browsing.

The rest of this file describes the longer-term requirements for a full browser.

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
