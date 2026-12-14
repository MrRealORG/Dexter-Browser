# Dexter Engine • Low-memory engineering study

[Research index](../README.md) · [Current task board](../../roadmap/README.md)

> Archived review of f0b6d62. Companion material is in `research-kits/Dexter-Memory-Lab.zip` in the offline handoff. Measurements here concern separate experiments.

**Research round 2 / 14 December 2026 / Windows x64 target**

Third-generation Core i3 · 6 GB RAM · integrated graphics · software rendering first

[Dexter roadmap reviewed at f0b6d62](https://github.com/MrRealORG/Dexter-Browser/blob/f0b6d627d1bf534af3099a3971dc48823132063a/roadmap/README.md) · Proposals for review · No engine performance claims

## Decision brief

**Make Dexter good at giving memory back.** A browser can launch with an excellent footprint and become unusable an hour later. Our first user scenario is reading a long page, scrolling through photos, switching between tabs and coming back to an article while other Windows applications are open. We need to protect the active page, stop obsolete work, and know which objects are still alive after navigation.

| Priority | Decision now | Evidence that could change the decision |
| --- | --- | --- |
| 1 | Make each document own its pending work. Give each large buffer a byte count, owner and release condition. | A trace shows a deliberately shared resource with a longer, bounded lifetime. |
| 2 | Paint only the viewport. Keep the first renderer simple enough to serve as the reference implementation. | A physical-PC scroll trace identifies repaint cost and demonstrates a benefit from a bounded cache. |
| 3 | When images arrive, start with one large decode at a time and size it for the displayed result. | Two concurrent jobs improve time to visible content without hurting input latency or exceeding memory headroom on the i3. |
| 4 | Treat idle, hidden, frozen and discarded as different states. | A workload needs a documented exception, such as a call, download or unsaved edit. |
| 5 | Delay a JIT, aggressive process sharing and a custom allocator. | A measured bottleneck, a regression test and a security review justify the complexity. |

**Evidence key.** Project reports below describe specific fixes or designs. Individual tracker reports are leads for tests. The experiments are offline Python and native codec measurements on Linux, plus a deterministic scrolling model. They do not measure a Rust implementation, the target i3 or a live website.

## 1 / What other engines learned the expensive way

### After a page goes away

| Evidence | Test or design for Dexter |
| --- | --- |
| [Ladybird, September 2026](https://ladybird.org/newsletter/2026-09-30/) found old documents retained across timed reloads by navigation and pending animation or idle callbacks. It reported 11 GB after four hours on one site and 15 GB after twenty hours on another. | Reload a synthetic article 100 times. Delay old callbacks past the next navigation. Count retiring documents and pending jobs after each settle. Keep intentional history entries in a separate ledger. |
| [Servo, October 2026](https://servo.org/blog/2026/11/25/october-in-servo/) fixed leaks spanning requests, modules and timers. Its [June report](https://servo.org/blog/2026/07/31/june-in-servo/) lists reload and canvas fixes. | Test cancellation at each stage, including a request that completes after its client goes away. Trace document, canvas and decoder lifetimes independently. |
| In [Servo issue 48613](https://github.com/servo/servo/issues/48613), an embedder reported freeing only about 6 MB from a roughly 529 MB image-heavy session after closing a view and trimming. The report points to graphics resources still in a global cache. | Measure four separate milestones. The view closed, the last document owner released, rendering work drained, and unused caches became reclaimable. Do not treat this one report as a general Servo measurement. |
| [Servo's image cache discussion](https://github.com/servo/servo/issues/46795) identifies the need to represent evicted images explicitly. [Mozilla bug 1388733](https://bugzilla.mozilla.org/show_bug.cgi?id=1388733) documents an animation freezing after an image was discarded during decoding. | Give resources a state and generation. Eviction must leave a way to decode again. Rapidly scroll away and back while an animation loads. Late jobs cannot resurrect a closed page. |

A small steady leak defeats a small installer. For illustration, retaining **2 MiB every 30 seconds** costs about **240 MiB per hour**. This arithmetic assumes the retained allocations remain live. It is a sensitivity example, not an observed Dexter leak.

### When a page looks idle

- [Ladybird's September report](https://ladybird.org/newsletter/2026-09-30/) describes a blocked script followed by continuous polling. Timer nesting was lost and the required delay was skipped. Offscreen GitHub spinners also kept presentation busy. **Test two different failures.** Count callbacks when a resource is absent, then count frames submitted when all visible pixels are unchanged. Blocking one request can increase CPU if the application retries.
- [Ladybird's January report](https://ladybird.org/newsletter/2026-01-31/) describes releasing paused video resources after a delay and cutting CPU color conversion. Give the user a fast short pause. Test longer pauses, seeks, frame retention and resume, including software fallback.
- [Ladybird's October report](https://ladybird.org/newsletter/2026-10-31/) separates style, layout and paint work from page scripting. [Chromium's compositor design](https://chromium.googlesource.com/chromium/src/%2B/refs/heads/main/docs/how_cc_works.md) discusses overhead and the trade between single- and multi-threaded operation. Start with a simple pipeline. When adding concurrency, coalesce superseded pending frames and compare input latency against extra buffers and synchronization.

### When the obvious optimization backfires

| Temptation | Evidence and recommendation |
| --- | --- |
| Delete every optional JavaScript optimization | [V8's Lite experiments](https://v8.dev/blog/v8-lite) found that removing feedback allocation could raise CPU time substantially. Later work deferred allocation until code was used enough. In a future Dexter runtime, measure execution counts, compiled bytes and the cost of running code again before deciding what to discard. |
| Keep every decoded image for smooth scrolling | [Chrome 89](https://blog.chromium.org/2021/03/advanced-memory-management-and-more.html) reclaimed unused resources even for foreground pages. Keep the visible result, reclaim cold entries and count any repeat decodes and scroll stalls. A low byte total with constant decoding is a failure. |
| Put all small textures in a single pool | [Mozilla WebRender](https://mozillagfx.wordpress.com/2021/02/04/improving-texture-atlas-allocation-in-webrender/) documents fragmentation and separating glyphs from images. Track reserved atlas area and actually occupied area. Measure mixed Urdu, emoji and photo-grid workloads before changing packing. |
| Judge a compiler by memory after a page settles | A [WebKit tracker report](https://bugs.webkit.org/show_bug.cgi?id=300780) describes a large peak during WebAssembly compilation. Record transient compile peaks independently of steady memory. Its figures describe one reporter's workload. |
| Keep one process to minimize RAM | [Chromium's site isolation discussion](https://www.chromium.org/Home/chromium-security/site-isolation/) and [Ladybird's process changes](https://ladybird.org/newsletter/2026-11-30/) show trade-offs in memory, isolation and failure scope. Preserve process boundaries for untrusted sites. Relieve pressure first through resources that can be recreated. |
| Trust one internal total | [Servo added tooling for untracked allocations](https://servo.org/blog/2026/06/30/may-in-servo/). [WebKit describes heap inspection](https://docs.webkit.org/Infrastructure/MemoryInspection.html). Compare the operating-system totals with owned allocations, including capacity, graphics, native libraries and temporary jobs. An unexplained difference requires investigation. |

## 2 / Offline experiments

The companion lab includes scripts, raw CSV files, environment details and a verification command. Every frame and input was synthetic. Figures below use MiB, where 1 MiB is 1,048,576 bytes.

### A. Two thumbnails with the same dimensions can have radically different peaks

**Method.** Four synthetic 4000 × 3000 JPEGs combine smooth gradients or dense colored edges with baseline or progressive encoding. Each uses quality 88 and 4:2:0 subsampling. Each run produces 500 × 375 RGB pixels. Compare full resolution and half, quarter and eighth linear resolution during decoding, followed by Lanczos resizing if necessary. Sixteen configurations × seven fresh processes in shuffled order give **112 trials**.

The host reported Linux x86-64 on an AMD EPYC 9V74, Python 3.12.16, Pillow 13.0.0 and libjpeg-turbo 3.2.0. Measurements are medians. Peak RSS is the process high-water mark through decode and resize. Growth subtracts the initial high-water mark after opening the file and requesting scale. This includes native allocations and allocator behavior. It does not count a full browser. Time excludes startup, header parsing, output hashing and saving.

| Input | Linear decode size | Process peak MiB | Peak growth MiB | Decode + resize ms | 95th percentile channel difference |
| --- | --- | ---: | ---: | ---: | ---: |
| Smooth, baseline | Full | 69.10 | 52.50 | 162.9 | 0 |
| Smooth, baseline | ¼ | 21.72 | 5.12 | 24.7 | 1 |
| Smooth, baseline | ⅛ | 17.53 | 0.93 | 8.7 | 1 |
| Smooth, progressive | Full | 96.97 | 80.38 | 252.2 | 0 |
| Smooth, progressive | ¼ | 53.97 | 37.37 | 73.1 | 1 |
| Smooth, progressive | ⅛ | 51.85 | 35.25 | 61.0 | 1 |
| Edges, baseline | Full | 69.10 | 52.50 | 238.8 | 0 |
| Edges, baseline | ¼ | 21.72 | 5.12 | 100.2 | 8 |
| Edges, baseline | ⅛ | 17.53 | 0.93 | 76.0 | 29 |

**Interpretation.** The progressive smooth file was smaller on disk, 607,687 bytes versus 696,319. At one-eighth size, it still needed about 34.3 MiB more peak growth. The [codec's memory documentation](https://github.com/libjpeg-turbo/libjpeg-turbo/blob/3.2.0/doc/libjpeg.txt#L3197-L3226) explains why. Multi-scan JPEGs can require a coefficient buffer for the entire input. For the chosen sampling, 12 million pixels × 3 bytes is about **34.33 MiB** before the output and other costs. This numerical agreement is consistent with the explanation, not an allocation trace.

**Quality matters.** Channel differences are absolute differences on an 8-bit scale against full decode followed by Lanczos resizing, across all RGB channel values. The reference is a comparison choice. This metric does not establish perceptual quality. On the edge-heavy case, a quarter-scale intermediate reduced the 95th percentile difference from 29 to 8 for about 4.2 MiB of additional peak growth. Do not force a single thumbnail scale for diagrams, photos and zoomed content. Preserve full-resolution semantics for image data readback and editing.

**Decision.** Estimate scratch space from format, encoding, source dimensions and sampling. Include the output surface and any overlapping previous scale. Choose a decode resolution for the actual physical display size and zoom. Use resolution buckets to avoid caching every one-pixel resize. Recheck the assumptions on the actual Rust decoder. [Mozilla's decode-time scaling work](https://bugzilla.mozilla.org/show_bug.cgi?id=1124084), [Pillow's JPEG modes](https://pillow.readthedocs.io/en/stable/handbook/image-file-formats.html) and the [Rust jpeg-decoder API](https://docs.rs/jpeg-decoder/latest/jpeg_decoder/struct.Decoder.html) establish options to investigate. No library has been selected.

### B. Four large decodes can turn a throughput win into a memory problem

**Method.** Run four independent decode requests for the same smooth progressive test data, one-eighth output scale. This deliberately disables reuse to model a burst of equally expensive images. Start each group together, retain all four output byte strings and compare their hashes. Repeat five times for each worker count, each run in a fresh process. Thread barriers increase overlap. This does not model all the work a tab performs.

| Concurrent workers | Median peak RSS | Growth over starting high-water mark | Median time for all four | Observed range |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 54.69 MiB | 38.42 MiB | 222.9 ms | 201.8–295.0 ms |
| 2 | 89.54 MiB | 73.27 MiB | 149.8 ms | 126.1–191.2 ms |
| 4 | 156.08 MiB | 139.81 MiB | 91.5 ms | 82.8–177.4 ms |

All configurations produced the same RGB output for this case. Compared with one worker, four used about **101.4 MiB more peak RSS** and completed the batch in about 41% of the median elapsed time. That trade could look very different on an older dual-core CPU sharing resources with the UI. The timing variation is a reason to rerun on target hardware.

**Decision.** Coalesce equivalent in-flight requests where permitted by origin, credentials, response identity, decode settings and cache partition. Give visible work priority. Start with one large decode. Admit the second only if reserved bytes and measured responsiveness permit it. Use a small shared worker pool across tabs. Do not start four workers per tab.

### C. Should Dexter cache more page tiles?

A deterministic model covered **144 combinations** of two scroll traces, three viewport sizes, three tile widths and eight cache budgets. Each trace starts at zero, moves down in 64-pixel steps, then returns. Each layer is static, aligned at x = 0 and drawn in RGBA8 with square tiles. Visible tiles are pinned. The least recently used nonvisible tiles leave first. No prefetch, compression, partial tiles, horizontal scroll, transforms, GPU copies, nested scrollers or repaint invalidations are included.

**The table counts total pixel data rasterized across the trace.** This measures repeated work. It is neither live memory nor wall-clock speed.

| 1366 × 768, 256 px tiles | Short trip, 1024 px down and back | Long trip, 16,384 px down and back |
| --- | ---: | ---: |
| Full viewport every frame | 132.06 MiB | 2053.00 MiB |
| 6 MiB tile budget | 15.00 MiB | 195.00 MiB |
| 8 MiB tile budget | 13.00 MiB | 193.00 MiB |
| 12 MiB tile budget | 10.50 MiB | 189.00 MiB |
| 32 MiB tile budget | 10.50 MiB | 169.00 MiB |
| 64 MiB tile budget | 10.50 MiB | 137.00 MiB |
| Ideal retained viewport plus newly exposed strips | 14.67 MiB | 174.75 MiB |

Short trips receive no further raster saving above 12 MiB in this trace. A 64 MiB budget helps on the longer trip, but that memory competes with images and other tabs. The ideal strip approach excludes the cost of moving existing pixels and fails without extra work when content changes or a header stays fixed. Compare it on hardware before adopting tiles.

**A fixed cap can be too small.** At vertical misalignment, the visible tile set must fit before any re-use is possible in this model.

| Physical viewport | 128 px tiles | 256 px tiles | 512 px tiles |
| --- | ---: | ---: | ---: |
| 1366 × 768 | 4.81 MiB | 6.00 MiB | 9.00 MiB |
| 1920 × 1080 | 9.38 MiB | 12.00 MiB | 16.00 MiB |
| 2049 × 1152 | 10.63 MiB | 13.50 MiB | 20.00 MiB |

The last row illustrates 1.5× scaling of a 1366 × 768 logical area. At that scale even 12 MiB cannot hold the worst-case visible set of 256 px tiles. If a full tile plan cannot fit, draw directly into a viewport buffer. Do not continually evict and rebuild visible tiles. A smaller tile can reduce wasted edge pixels but increase lookups, draw commands and bookkeeping. Measure all three.

## 3 / A practical design for 6 GB systems

### Start with ownership and admission control

Maintain a shared accounting service for all Dexter processes. During D01–D06 the service can be a simple per-engine struct with a test double. Each large allocation has an owner, category, live bytes, reserved capacity, reclaimable bytes and high-water mark. Record a resource only once even if several consumers refer to it. Attribute shared resources without adding the same bytes to multiple totals.

1. Read dimensions and compute a checked upper estimate for output, scratch space, scale changes and conversion. Reject overflow and unsupported dimensions before allocating.
2. Reserve estimated peak bytes **before** dispatch. Include reservations held by running jobs. Pending work that owns encoded data also has a cost.
3. If the reservation does not fit, drop speculative work and reclaim unused surfaces. Try a cheaper valid representation or serialize the job. A visible job larger than the entire allowance needs a bounded fallback or an explicit failure, never an endless retry.
4. On completion, convert the estimate to the real retained capacity. Release scratch reservations on every exit, including cancellation and errors. Charge old and new buffers together until the old one is safe to free.
5. On navigation, invalidate the document generation. Ignore obsolete completions, release their resources and bound delayed graphics cleanup. Give history entries explicit owners and eviction rules.

### Starting values to test, not shipping limits

These are **optional cache allowances across the browser**, above required visible surfaces. They are hypotheses for a controlled experiment. The application, fonts, DOM, script heap, native libraries, file mappings, GPU resources and unavoidable job memory still contribute to the total.

| Reclaimable category | Normal experiment | Under pressure | First eviction |
| --- | ---: | ---: | --- |
| Decoded images outside the visible region | 32 MiB | 4 MiB | Stale scale variants, then distant content |
| Nonvisible page tiles across tabs | 8 MiB | 0 | Background and farthest tiles |
| Cold glyphs and shaped text runs | 4 MiB | 1 MiB | Inactive document entries |
| Reusable scratch buffers after a job ends | 4 MiB | 0 | Largest idle buffers |
| **Combined optional ceiling** | **48 MiB** | **5 MiB** | Allocate only on demand |

The 43 MiB difference is possible headroom if all categories were full. It is **not** a measured saving. Test normal ceilings of 24, 48 and 96 MiB using the same workload. Measure decode repeats, missing frames, reopen costs and peak memory. Choose the smallest setting that keeps the session responsive. Tile values in the model include visible tiles. These optional allowances exclude them.

### When Windows reports pressure

[Microsoft's API](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-creatememoryresourcenotification) distinguishes low and high memory signals, with a range where neither applies. [Firefox's Windows account](https://hacks.mozilla.org/2021/10/tab-unloading-in-firefox-93/) explains why physical availability and remaining commit space both matter. A process can face allocation failure despite apparently available RAM. Paging can also make an otherwise functioning machine feel frozen.

| State | Response | Exit test |
| --- | --- | --- |
| Normal | Bounded reuse. Schedule visible work ahead of prefetch. | A pressure signal, low commit headroom or a large reservation that cannot fit prompts review. |
| Constrained | Stop speculative jobs, shrink optional caches, pause nonessential background activity and serialize large decodes. | Recheck headroom and actual bytes released after cleanup. |
| Critical | Cancel unnecessary queued work. Freeze eligible tabs. If still necessary, discard one recoverable tab, then measure again. | Stop discarding as soon as headroom recovers. If no safe victim exists, fail the new optional allocation. |
| Recovery | Require sustained recovery before increasing allowances gradually. Do not immediately reload discarded content. | Return to normal once the workload is stable. Test oscillating pressure signals. |

Prioritize preserving typed work, media playback, calls, active transfers and private-session boundaries. [Edge describes sleeping before discarding](https://blogs.windows.com/msedgedev/2022/12/06/sleeping-tabs-edge-105-sleep-before-discarding/), [Firefox lists media exclusions](https://support.mozilla.org/en-US/kb/unload-inactive-tabs-save-system-memory-firefox), and [Chrome's lifecycle model](https://developer.chrome.com/docs/web-platform/page-lifecycle-api) explains why discarded pages cannot be trusted to save state at the last instant. Keep transfers independent from page lifetimes. Never persist private form data just to support unloading.

## 4 / Rust choices with measurable consequences

- **Document tree.** Start with a document-owned arena and stable indices for parent, first child and next sibling. Test generation checks before reusing slots. Do not let a stale handle identify a different node. Retain detached nodes only while an external reference requires them once scripting exists. [Rust's reference-cycle guidance](https://doc.rust-lang.org/book/ch15-06-reference-cycles.html) explains why strong reference counts alone do not guarantee cleanup.
- **Compact handles.** [Rust guarantees](https://doc.rust-lang.org/std/num/type.NonZeroU32.html) that an optional nonzero 32-bit integer fits in four bytes. Three 4-byte links instead of three 8-byte links across 100,000 nodes save 1,200,000 raw bytes, about 1.14 MiB before alignment, generations and side tables. Use actual type sizes and allocator totals. If the extra safety metadata cancels the saving, keep the simpler representation.
- **Hot and rare fields.** Store rarely used metadata such as inspector bookkeeping separately. Intern repeated tag names and class tokens within a bounded owner. Avoid a permanent global pool for arbitrary page strings. Deduplicate immutable style values when both correctness and memory improve.
- **Capacity and reuse.** A Rust [Vec retains capacity when cleared](https://doc.rust-lang.org/std/vec/struct.Vec.html). A one-time giant page can leave a reusable scratch buffer at its worst-ever size. Reuse small buffers. Release outliers when retiring a page or under pressure. Avoid reallocating on every frame. Use checked sizes and fallible reservations where supported, and document dependencies that still allocate infallibly.
- **Text.** Cache shaped runs with font identity, size, language, direction, features and scale. Retain stable glyph identity when atlas entries move. Test Latin, Urdu, mixed digits and emoji after eviction. Reclaim cold entries without breaking joining or letter placement.
- **Software and integrated graphics.** Count decoded pixels, staging buffers, CPU fallback copies and submitted GPU work separately. Where available, watch the [DXGI budget and usage](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_4/ns-dxgi1_4-dxgi_query_video_memory_info). Avoid keeping duplicate representations alive indefinitely. Reproduce a renderer reset and compare the software frame after recovery.
- **JavaScript and developer tools.** Start with diagnostics that do not themselves retain document objects. Cap trace buffers. Close the inspector and prove the inspected page can be released. When scripting arrives, connect DOM and script lifetime accounting. Keep expensive feedback data and compilation on a measured path.

**Ordering matters.** Saving 1.14 MiB of theoretical link storage is useful at scale, but this experiment spent over 100 MiB extra on three additional concurrent decodes. Implement clear ownership and instrumentation early. Optimize struct layout once a profile identifies a significant category.

## 5 / Test plan for the actual PC

[Microsoft's Edge memory guide](https://blogs.windows.com/msedgedev/2021/01/13/investigate-microsoft-edge-memory-usage/) distinguishes private committed bytes from private resident working set. Use [PROCESS_MEMORY_COUNTERS_EX](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex) for private commit and report private working set through [EX2](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2) only where supported. If private residency is unavailable, label the substitute explicitly. Summing all process working sets double-counts shared pages. A smaller working set after paging does not prove that memory was released.

**Run protocol.** Record CPU model, usable RAM, OS build, storage type, graphics driver, display scale, power mode, application revision and cache conditions. Collect simultaneous process-tree samples at fixed intervals, plus per-allocation peak counters for short bursts. Sum per-process values at the same timestamp before finding a peak. Keep CPU time per logical core, frame times, memory pressure and raw failure counts. Compare equivalent output. Record timing with diagnostics on and off.

| Phase | Proposed workload | What would stop a release or trigger investigation |
| --- | --- | --- |
| D01–D03 | Parse and drop 100 documents with 1,000 then 10,000 nodes, including cancelled work. | Owned nodes or live jobs accumulate after the owner is gone. |
| D04–D05 | Edit one style in a long article, resize repeatedly and return to the original viewport. | Geometry differs from a fresh render or layout visits grow unexpectedly with nesting. |
| D06–D07 | Scroll a 100,000-pixel article up and down. Measure direct viewport rendering, strip reuse and bounded tiling only when available. | A page-sized surface appears, old pixels remain or input becomes unresponsive. |
| D07–D08 | After a 10-second settle, collect 60 seconds idle, minimize, restore, and repeat. | A static page drives self-scheduled redraws. Separate compositor or OS exposure events from engine requests. |
| Images | Repeat baseline and progressive JPEG loads using 1, 2 and 4 workers, zoom and return, and cancel halfway. | Peak reservations are exceeded, stale frames return, quality drifts or heavy decode work delays input. |
| Interactive pages | Repeat 100 reloads, then perform a four-hour auto-refresh soak with private test data. | Unbounded retained documents, requests, timers, textures or inspector snapshots. |
| Browser shell | Open ten tabs, keep one edit and one media session active, signal artificial pressure, release it and reopen retired tabs. | Lost work, broken playback, pressure oscillation, repeated reloads or an expanding backlog. |
| Recovery | Close all test tabs, drain jobs and sample immediately, after 5 seconds and after 60 seconds. Repeat the cycle. | Live objects keep growing after warm-up. Investigate allocator retention separately before declaring a leak. |

For a first comparison, run each test variant in at least five independent sessions in rotating order. Keep medians, ranges, worst failures and frame-time tails. At 60 Hz the nominal frame budget is 16.7 ms. A 30 Hz fallback has 33.3 ms. If a memory-saving option makes scrolling materially worse, retain the measured trade-off and leave it opt-in or revise it. Do not advertise low-end performance until the actual PC passes the workload.

### Development recommendation

For the next Dexter change, add document lifetime counters, an allocation ledger and a repeatable teardown test to the [existing roadmap](https://github.com/MrRealORG/Dexter-Browser/blob/f0b6d627d1bf534af3099a3971dc48823132063a/roadmap/README.md). Add image admission control when the loader exists. Leave the public performance targets provisional. A 100,000-site study will later tell us which failure patterns are widespread. The experiments here answer the smaller design question of what to measure first.

### Limits and reproducibility

The companion **Dexter-Memory-Lab.zip** contains the scripts, 112 single-job rows, 15 four-job rows, 144 tile simulations, input hashes, summary tables and a 20-case engineering checklist. The JPEG experiment is a controlled demonstration with two constructed RGB patterns, one codec and one output size. The progressive and baseline files use the same starting arrays but different encodings. Machine scheduling and filesystem cache can affect elapsed time. Reproduce the tests with licensed photos, screenshots and the actual candidate Rust libraries before choosing a decoder or worker threshold.

The archive contains no website captures, user profiles, credentials or live-site crawler. No browser was automated, no GitHub changes were made and no results were collected on the target PC.
