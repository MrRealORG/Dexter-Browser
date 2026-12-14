# Dexter Browser

[Project home](../README.md) · [Engine](../engine/README.md) · [Release plan](../roadmap/README.md)

The Windows host now includes local files, a small address field and experimental HTTPS reading. E-002 started with an interactive offline demo and Run JS for trusted local files. E-003 adds keyboard and form events, a launch checklist sample and damage repaint. [Try E-003](../START-HERE.md). The original C-001 desktop window was observed running by the owner. Native checks of the new build are pending.

## The first browser preview

A user should be able to enter an address, see the real destination, move back and forward, cancel navigation, open a second tab and recover if a page stops responding. A download must show its origin, status and destination. Basic navigation must work with the keyboard and high display scaling.

The application owns the trusted address bar, tab lifecycle, profiles, settings, prompts and downloads. The engine supplies content, navigation events, page metadata and drawing output. Page code cannot draw over browser controls or approve its own permissions.

## Rendering controls

| Setting | Behavior to implement | What a user can verify |
| --- | --- | --- |
| Ultra Soft | Render page content on the CPU, without relying on a dedicated GPU | The current backend stays visible in diagnostics |
| GPU | Request acceleration on supported hardware | A failed initialization or device loss returns to CPU with a reason |
| Auto | Select a tested backend according to availability and measured reliability | Show the backend actually running, including fallback |

CPU rendering comes first. Auto can become the default once both backends are tested. Ultra Soft describes page rendering. The operating system may still use graphics hardware to display the window.

## Feature backlog

| Area | Planned behavior | Test before calling it supported |
| --- | --- | --- |
| Tabs and sessions | Pinned and grouped tabs, optional vertical tabs, restore after a crash, sleep inactive pages and unload under memory pressure | Avoid losing unsubmitted input or interrupting active media and downloads |
| Navigation and data | Search, bookmarks, history, profiles, private windows and site-data controls | Separate profiles and check what survives closing the last private window |
| Downloads | Progress, cancellation, destination choice, pause and safe resume where supported | Handle changed files, name conflicts, interrupted transfers and low disk space |
| Extensions | Permission controls, developer loading, an API support list and per-extension resource accounting | Revoke permissions and confirm access ends. Test each supported API separately |
| Privacy | Transparent tracking controls, per-site permissions and optional content blocking | Explain blocked requests and provide reversible site exceptions |
| Accessibility and interface | Zoom, themes, shortcuts, reduced motion, keyboard focus, screen-reader support, compact layout and optional split view | Exercise the same navigation flow without a mouse and at high scale |
| Later features | Password manager, PDF viewing, picture-in-picture, media controls, command palette and resource monitor | Review storage, untrusted content handling and background cost for each feature |

A store and broad WebExtensions compatibility need separate maintenance and security plans. Avoid promising existing extension support until actual extensions pass permission and behavior checks.

## Developer tools

Start with F12 to inspect a selected node, computed CSS, matched rules and box dimensions. Editing a style should update the same engine instance the user sees. Next add a console and a network panel that distinguishes failed, blocked and cancelled requests.

Later add a JavaScript debugger, storage inspector, performance timeline, frame statistics, memory profiling, responsive view and accessibility inspector. Keep inspection scoped to the selected tab. Stop expensive collection when tools close. Exported diagnostics must omit cookies, tokens and private content by default.

## Visual direction

Aim for a compact native desktop UI with legible labels, clear focus and optional motion. Show useful content even on a small screen. Do not make effects, background services or startup animation prerequisites for navigation. Colors, icon and final branding remain open.
