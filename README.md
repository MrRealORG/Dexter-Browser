# Dexter Browser

**An independent Rust browser for older PCs, powered by Dexter Engine.**

**Dexter-E-003** · Windows x64 local JavaScript preview with DOM events · Native retest pending

[Start here](START-HERE.md) · [Build and checks](handoff/BUILD.md) · [Security scope](security/README.md)

Dexter reads local files and provides a separate opt-in reader for public HTTPS HTML. Its Rust engine parses the content, computes style and layout, and paints pixels with either host-supplied outline masks or a deterministic bitmap fallback. The host provides system fonts, HTTPS retrieval, a small address bar and in-memory back navigation. The [new Rust interpreter](crates/dexter-js/README.md) runs the built-in demo and explicitly enabled local pages. No remote JavaScript, authentication, remote stylesheets, GPU or sandbox yet. Use only trusted public documents.

## Build on Windows x64

Install stable Rust and the MSVC C++ build tools. From the repository root, run

```powershell
cargo fetch --locked
cargo run --profile desktop --locked --offline -p dexter-window
```

The first command downloads the desktop dependencies pinned in `Cargo.lock`. The engine and JavaScript interpreter use only the Rust standard library. See [Start here](START-HERE.md) for the demo and [build notes](handoff/BUILD.md) for verification commands.

## What matters to someone using Dexter

A person with a third-generation Core i3, 6 GB of RAM and integrated graphics should be able to open an article, scroll through it and switch back to another app without the machine grinding to a halt. That's our design target. We will measure how much work Dexter does when a page changes and how little it does when the page is idle.

Dexter Engine will handle web content. Dexter Browser will provide the desktop experience. We will build the engine first and use a small test window to see what it draws. The full browser comes later.

## What we are building first

The first demo opens a **local HTML page** in a native window. Dexter reads its text and CSS, computes positions and paints pixels on the CPU. Resize the window and the text wraps again. Scroll a long page and the last line becomes visible. The same engine must produce a testable frame without a window.

We will write the core in Rust. No Chromium, WebKit, Gecko, Servo, Electron or embedded WebView will render pages for Dexter. We can use focused libraries for jobs such as window creation, fonts and cryptography. The [decision record](decisions/README.md) explains where that boundary lies.

## Where to work

| If you want to… | Start here |
| --- | --- |
| Give a builder the first assignment | [Start here](START-HERE.md) |
| Exchange a build or repeat a review | [Handoff guide](handoff/README.md) · [Build notes](handoff/BUILD.md) · [QA report](testing/reports/README.md) |
| Find the three research reviews and 44 proposed cases | [Research index](research/README.md) |
| Choose a task or check what is finished | [Roadmap and task board](roadmap/README.md) |
| Implement the parser, layout or renderer | [Dexter Engine](engine/README.md) |
| Understand the desktop app, extensions and F12 tools | [Dexter Browser](browser/README.md) |
| Find the first test page or plan the 100,000-site study | [Testing and compatibility](testing/README.md) |
| Measure CPU, memory, speed and download size | [Performance](performance/README.md) |
| Review isolation, privacy and safe browsing boundaries | [Security and privacy](security/README.md) |
| Understand the naming, architecture and release decisions | [Decisions and open questions](decisions/README.md) |
| Set up a contribution and check a change | [Contributor guide](contributing/README.md) |
| Resume work from another agent | [Agent instructions and handoff](AGENTS.md) |

## How we will judge progress

1. **Correct output.** Check page structure, text wrapping, pixels and interaction against explicit expectations. An empty frame can be very fast.
2. **Measured cost.** Compare the same work on the same machine. Record missed features, slow frames, memory peaks, crashes and timeouts.
3. **Real coverage.** Start with local tests. Expand to controlled pages, then a permitted sample of 100, 1,000, 10,000 and eventually 100,000 or more sites. A VPS can measure breadth. The target PC measures the user experience.

## Releases

**Dexter Browser** and **Dexter Engine** are the working names. **Dexter 1** is reserved for the first stable browser generation. Internal versions identify exact builds and fixes. Open-source distribution is the goal. A license, name clearance and a release date remain undecided. We will publish compatibility limits alongside any performance claims.
