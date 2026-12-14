# Dexter Engine · What Chromium gets right and where Rust can help

[Research index](../README.md) · [Current task board](../../roadmap/README.md)

> Archived review of f0b6d62. Companion material is in `research-kits/Dexter-Rust-Lab.zip` in the offline handoff. Measurements here concern separate experiments.

**Engineering study 03 · 14 December 2026**

Target · Windows x64 on a third-generation Core i3, 6 GB RAM and integrated graphics

Evidence · [Chromium source snapshot](https://github.com/chromium/chromium/commit/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648) · [Dexter roadmap snapshot](https://github.com/MrRealORG/Dexter-Browser/tree/f0b6d627d1bf534af3099a3971dc48823132063a) · Independent Rust experiments

## Recommendation

Keep Dexter independent. Make a fast, correct local reader the first product demonstration. The first comparison worth winning is a long article that opens promptly, wraps correctly, scrolls without stalls and returns memory after close on the reference PC.

Chromium's advantage comes from accumulated compatibility work, carefully optimized common operations and a process for detecting regressions. Rust gives Dexter useful control over storage, ownership and scheduling. Choosing Rust does not settle any performance comparison.

**Three immediate decisions**

1. **Store document links compactly.** Our small Rust record fell from 32 to 20 bytes with checked 32-bit links. The saving applies to that record only.
2. **Update the smallest region known to be safe.** Start with contiguous regions. Build a lookup index when affected elements are sparse and the index will be reused enough to cover its cost.
3. **Maintain two baselines.** Keep a simple full update to detect incorrect optimizations, and keep a measured previous build to detect regressions. A full update cannot catch an error shared by both paths, so verify against independent fixtures too.

This review includes a reproducible Rust laboratory with no third-party crates, 4 correctness tests, 5 build profiles and 5,400 timing samples. It does not implement a browser or measure Chrome, Dexter, Windows or the target i3.

## 1. Why other browsers use Chromium

[Chromium's Blink overview](https://developer.chrome.com/docs/web-platform/blink) lists Edge, Opera and Brave among its users. Chromium is the overall open-source browser project. Blink handles web rendering. V8 executes JavaScript and WebAssembly. Networking, compositing, browser controls and extensions involve additional systems. Firefox and Safari remain independent alternatives.

| Reason | Evidence | Cost Dexter takes on by remaining independent |
| --- | --- | --- |
| Websites behave as developers expect | [Microsoft's Edge announcement](https://blogs.windows.com/windowsexperience/2018/12/06/microsoft-edge-making-the-web-better-through-more-open-source-collaboration/) emphasizes compatibility and fewer platform differences for developers to test. | Implement standards, reproduce compatibility bugs and distinguish defects from sites serving different content. |
| Existing browser capabilities | [Brave's engineering rationale](https://brave.com/faq/) points to extension support, compatibility, update frequency and code sharing with Android. | Maintain an API coverage list. Test real extensions and platform integration separately. |
| Reusable architecture | Chromium's [content layer](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/content/README.md#L4-L24) supplies common rendering and process infrastructure. The layer explicitly separates browser-specific features. | Define the engine-to-host interface, cancellation, isolation and the boundaries of privileged UI. |
| Continuous quality control | Chromium [exchanges web tests with upstream](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/docs/testing/web_platform_tests.md#L3-L16), [runs performance benchmarks and investigates regressions](https://developer.chrome.com/blog/chromium-chronicle-20), and documents a [regular release cycle](https://chromium.googlesource.com/chromium/src/%2B/HEAD/docs/process/release_cycle.md). | A small team needs a maintainable test set, clear regression reports, reproducible builds and an update plan. |

These sources explain the decisions of specific projects. They cannot establish that Chromium is fastest for every page or machine. A fork also incurs continuing integration costs. An independent engine can choose a different design, but must do the compatibility work itself.

### Chromium already uses Rust

Chromium's [engineering updates](https://www.chromium.org/Home/chromium-security/quarterly-updates/) describe moving PNG parsing to Rust in Chrome 139. At the reviewed revision, its [PNG dependency record](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/rust/png/v0_18/README.chromium#L1-L9) identifies the crate, version and shipping status. That is a useful example of a narrowly scoped substitution accompanied by testing. It does not mean Chrome is written entirely in Rust or that a rewrite alone would outpace it.

**Dexter policy.** Own the web engine and its behavior. Evaluate specialist Rust libraries for image formats, cryptography and text. Measure default features, transitive native dependencies, supported platforms, maintenance, safety and footprint before adoption. Keep renderer independence separate from the question of operating-system APIs.

## 2. What the Chromium source actually does

The following links point to code and design notes at commit `260e62b4b8cbc9ee5f4d6e9f909a668a1e527648`. These observations inspired the experiments. No Chromium code is included in the lab.

| Chromium decision | Why it helps | Dexter action and failure test |
| --- | --- | --- |
| [Specialized HTML fragment parser](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/html/parser/html_document_parser_fastpath.cc#L407-L431) | For a restricted set of innerHTML fragments it can reference the original input and fall back when it cannot preserve behavior. | First implement the ordinary parser. Later borrow unmodified UTF-8 spans while the input lives. Test entities, invalid nesting, multibyte boundaries and an unsupported token near the end. Roll back speculative state before retrying. |
| [Rule buckets](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/css/rule_set.h#L199-L218) | Related rules are compacted together for repeated matching, with a setup cost. | Bucket candidate rules by class, ID or tag and keep a catch-all collection. Preserve cascade origin, specificity and source order. Time construction separately. |
| [Pending style invalidation](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/css/style-invalidation.md#L15-L50) and [subtree fallback](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/css/invalidation/style_invalidator.cc#L187-L214) | Changes can be collected, then evaluated conservatively. Overestimating work preserves correctness when the affected set is unclear. | Merge overlapping dirty roots. Test inheritance, moving a subtree, sibling selectors and later relational selectors. Fall back to wider recomputation on uncertainty. |
| [Computed style differences](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/style/computed_style.cc#L721-L786) and [paint invalidation](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/paint/README.md#L224-L245) | Geometry changes and repaint-only changes need different work. | Changing only a simple background color should not cause text shaping or layout. Changing font size must revisit line breaks. Inspect both frame output and stage counts. |
| [RenderingNG stages](https://developer.chrome.com/docs/chromium/renderingng-architecture) and [tile selection](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/docs/how_cc_works.md#L233-L265) | Some updates can bypass expensive stages. Visible content and pending frames have different urgency from offscreen work. | Start with one viewport. On static scroll, reuse valid layout. Compare direct repaint, retained strips and bounded tiles before adding extra buffers. |
| [Task priorities](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/platform/scheduler/TaskSchedulingInBlink.md#L109-L134) and [shared workers](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/docs/threading_and_tasks.md#L66-L82) | Input and active gestures receive priority. Starvation prevention and a shared pool limit scheduling pathologies. | Use a bounded queue and coalesce obsolete work. Test input during large decodes and verify required lower-priority jobs eventually finish. |
| [Network service boundaries](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/services/network/README.md#L11-L46), [separate contexts](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/net/docs/life-of-a-url-request.md#L81-L91) and [request scheduling](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/services/network/resource_scheduler/resource_scheduler.cc#L102-L128) | Crossing threads and processes costs time. Cookie, cache and connection reuse depend on context. Lower-priority loads can be deferred. | For future controlled networking, count queue delay, transfer bytes, copies and cancellations. Never reuse private-profile resources in a normal profile. |
| [Preload scanner](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/core/html/parser/html_preload_scanner.cc#L326-L351) | Resource discovery can run ahead of normal processing. [Priority matters](https://developer.chrome.com/docs/modern-web-guidance/guides/performance/optimize-preload-priority) when competing for bandwidth. | Defer preloading until the loader is correct. Measure duplicate fetches and bytes abandoned after navigation. Give visible CSS and fonts priority over speculation. |
| [Text fallback handling](https://github.com/chromium/chromium/blob/260e62b4b8cbc9ee5f4d6e9f909a668a1e527648/third_party/blink/renderer/platform/fonts/shaping/harfbuzz_shaper.cc#L182-L205) | A font may not contain every character or variation requested. | Preserve text ranges and direction. Include Urdu with Latin digits, combining marks and emoji. Verify glyph choice, wrapping, cursor motion and fallback after cache eviction. |

Two distinct ideas are easy to confuse. A **rule index** finds rules that might match a node. An **invalidation mechanism** finds nodes that might need updating after a change. Our experiment below models the second problem using known groups. It is simpler than Blink and cannot be used to estimate Blink's performance.

### JavaScript, the browser shell and isolation

- The [V8 JSON serialization case study](https://v8.dev/blog/json-stringify) shows how a guarded common path can avoid general work when no observable side effects are possible. The useful principle for Dexter is an explicit eligibility test with a correct fallback. A getter, proxy or unexpected character encoding must not silently change results.
- [V8's lower-memory experiments](https://v8.dev/blog/v8-lite) also show that removing optimization data can raise CPU cost. Delay expensive language-runtime features until there is a tested interpreter and a real workload.
- [Chrome content scripts](https://developer.chrome.com/docs/extensions/develop/concepts/content-scripts) use isolated execution environments. Extension support will require permissions, execution contexts, messaging, lifecycle and update rules. A working JavaScript parser alone does not provide that system.
- Preserve [isolation between sites](https://www.chromium.org/Home/chromium-security/site-isolation/) and the trusted browser interface. On a low-memory PC, cut duplicated resources, stale work and inactive caches before considering process reuse. Compare recovery and failure scope as well as memory.

## 3. Experiment A · Compact Rust document records

**Question.** How much space do we save by changing the width of three links while leaving two 32-bit fields unchanged?

The test uses Rust records with explicit C-compatible field layout. Both use one-based optional nonzero integer indices into the same kind of contiguous array. Zero represents absence. The large version uses machine-width indices. The compact version uses 32-bit indices with checked creation. [Rust specifies the optional nonzero representation](https://doc.rust-lang.org/std/num/type.NonZeroU32.html). This is a safe index experiment, separate from Chromium's [pointer compression work](https://blog.chromium.org/2023/04/more-ways-were-making-chrome-faster.html).

| Storage on the tested x86-64 build | Machine-width links | 32-bit links |
| --- | ---: | ---: |
| Link fields per node | 24 bytes | 12 bytes |
| Two other fields | 8 bytes | 8 bytes |
| Total per record | 32 bytes | 20 bytes |
| 131,072 records | 4.00 MiB | 2.50 MiB |

**Observed saving · 1.50 MiB, or 37.5% of this array.** The experiment uses only the sibling link during traversal. It excludes attributes, strings, script objects, stylesheets, images, alignment of other structures, allocator overhead and generation metadata. These objects are not a real DOM. Both arrays exist in the test process. This is a layout measurement, not a process memory reduction.

We followed the sibling links across every record six times per sample. The two layouts returned the same checksum. The primary reporting profile uses optimization level 3 and ThinLTO. Times are medians of 45 samples on the server.

| Six traversals | Machine-width links | 32-bit links |
| --- | ---: | ---: |
| In storage order | 2.103 ms | 1.930 ms |
| Fixed shuffled order | 24.688 ms | 17.502 ms |

**Keep related records close together.** In this test, switching the compact array from ordered to shuffled links cost much more than switching link width. A shuffled chain creates dependent loads. Layout engines also process trees, strings and style references, so measure real traversal patterns before choosing final storage.

A robust design needs a document identity and a reuse policy. For the initial static tree, keep indices local to one owner and avoid slot recycling. Later use generation-checked handles where references cross document or asynchronous boundaries. Recalculate the record size after adding those checks. Never trade a stale-reference check for a smaller number.

## 4. Experiment B · Which nodes should be recomputed?

**Model.** A page contains 256 groups of 256 children, or 65,536 children. Toggling a group's active flag changes one non-inherited color property for matching children. The sparse case has four matching children in each group. The dense case matches all 256. A trace has 32 mutation rounds. Each round changes 1, 32 or all 256 groups.

**Three strategies**

- **Full** updates every group in document order using the same per-group routine as the range path.
- **Range** updates contiguous child ranges of changed groups. The caller provides the group identities.
- **Index** stores matching child indices by group. Only matching entries are updated. Index construction is timed separately.

| Affected groups per round | Matching children | Full, µs | Range, µs | Index, µs |
| ---: | --- | ---: | ---: | ---: |
| 1 | 4 of 256 | 251.03 | 2.90 | 0.21 |
| 32 | 4 of 256 | 669.02 | 93.29 | 5.23 |
| 256 | 4 of 256 | 673.46 | 734.99 | 48.07 |
| 1 | 256 of 256 | 255.49 | 2.36 | 8.15 |
| 32 | 256 of 256 | 709.22 | 73.79 | 152.24 |
| 256 | 256 of 256 | 772.58 | 645.12 | 1,516.36 |

All times are median **per 32-round trace**, excluding index construction. These are tiny, warmed operations. They include writes to a color array, without full selector matching, dynamic structure changes, layout, paint, event handling or input latency. The code does not parse actual CSS. Only the timing for the relevant update loop is compared.

### When the memory cost is justified

| Index cost | Sparse | Dense |
| --- | ---: | ---: |
| Extra vector capacity, including group offsets | 6,152 bytes | 264,200 bytes |
| Median construction time | 37.15 µs | 86.13 µs |

With one changed group and sparse matches, the estimated cost of a single trace using a new index is **37.36 µs**. The range path takes **2.90 µs**. At measured median costs the index recovers its initial expense after roughly 14 such traces, about 448 rounds, assuming unchanged membership. With 32 changed groups and sparse matches, a single trace plus construction already costs less than a range scan.

For dense matches and 32 changed groups, the index took about **2.06 times as long** as the range path before counting setup. A global index can cost memory and CPU at the same time.

**Dexter decision.** Implement a full reference path and simple dirty ranges first. Track dirty coverage, match density, update frequency, build cost and retained bytes. Add an index only to a proven hotspot. Rebuild or invalidate it when membership changes. Do not hard-code the experimental crossover. Global changes can be cheaper to process as a single ordered sweep.


## 5. Experiment C · How much speed does a smaller build cost?

All five Linux executables contain the same Rust benchmark. All use one code generation unit and stripped symbols. The lab's release profile is explicitly configured. It is not the unmodified Cargo default. No machine-specific CPU flags were requested. Lower values in the timing columns are better.

| Profile | Optimization / LTO | Executable KiB | Sparse range, µs | Sparse index, µs | Dense range, µs |
| --- | --- | ---: | ---: | ---: | ---: |
| release | 3 / off | 351.98 | 92.68 | 5.60 | 73.18 |
| speed | 3 / thin | 338.91 | 93.29 | 5.23 | 73.79 |
| balanced | 2 / thin | 331.66 | 259.13 | 5.17 | 205.13 |
| small | s / thin | 322.45 | 219.00 | 5.43 | 242.76 |
| tiny | z / thin | 325.14 | 666.97 | 8.96 | 495.32 |

The three timings use 32 changed groups per round. The size-oriented **s** profile saved only 16.46 KiB versus speed on this binary. Its dense range case took about 3.29 times as long. The **z** profile was larger than **s**. [Cargo's documentation](https://doc.rust-lang.org/cargo/reference/profiles.html) warns that optimization labels are not guaranteed rankings and that z disables loop vectorization. These measurements establish the difference on this workload, without identifying the exact compiler transformation that caused it.

**Starting recommendation.** Benchmark `opt-level = 3` with and without thin LTO on Windows. Keep size-oriented builds as comparison candidates. Retain separate symbols for crash diagnosis. Choose a portable target and measure a runtime-dispatched fast path where needed. Avoid globally setting [target-cpu=native](https://doc.rust-lang.org/stable/rustc/codegen-options/) for a build meant for other PCs. Revisit [profile-guided optimization](https://doc.rust-lang.org/rustc/profile-guided-optimization.html) only after Dexter has representative training workloads and separate held-out tests.

The sub-megabyte results concern a stripped command-line experiment using the Rust standard library and system runtime. They predict neither the download size of a browser nor the RAM it would require.

## 6. Engineering plan for the i3

### The first implementation sequence

| Roadmap point | Add | Independent test or measure |
| --- | --- | --- |
| D01 · foundation | One Rust workspace, headless entry, revision and build settings. Keep the research lab separate. | An offline smoke test works with no GPU or display. Check format, tests and lints. |
| D02 · fixtures | Small local test pages for sparse and dense style changes, nested content and long text. | Expected outputs are written independently of the optimized routine. |
| D03 · HTML | A document-owned tree, checked compact links and a simple parser. Store source ranges where safe. | Measure retained source bytes too. Holding one short span can keep a large buffer alive. Verify cancellation and document teardown. |
| D04 · CSS | Full style reference and dirty ranges for the supported subset. Separate candidate discovery from cascade resolution. | Compare every changed node after edits and moves. Count both scope discovery and recomputation. |
| D05 · layout | Explicit inputs, stable output and diagnostic counters. | A resize round trip matches a fresh layout. Repeated measurements of one leaf must have an explanation. |
| D06 · painting | CPU viewport target, clipped commands, then a damage-aware path. | Compare resulting pixels with fresh output. Instrument bytes copied and surfaces retained. |
| D07 · Windows | Event-driven window. Give input priority over optional work. Keep serial as a baseline. | Run idle, resize, scroll, minimize and restore on integrated graphics with the portable CPU path. |
| D08 · evaluation | Compare equivalent work at the same physical size and refresh setting. | Report cold and warm latency, peak and settled memory, input tails, output differences, crashes and unknowns. |

### Rust design choices that remain open

| Choice | Try first | Trigger to change |
| --- | --- | --- |
| Storage | Contiguous arrays and short-lived document ownership. Keep rare inspector metadata separate. | Real pages show pathological insert costs, detached-node retention or handle reuse needs. |
| String storage | Borrow during parsing when scoped safely. Store owned results at lifetime boundaries. Keep intern tables bounded. | Profiles show repeated copies or unexpectedly retained source text. |
| Concurrency | One owner for each mutable document. Send small immutable snapshots or changes to bounded workers. | Foreground latency misses its target and profiling identifies independent work worth distributing. |
| Data structures | Measure using realistic inputs including dense rules and adversarial shapes. | Introduce specialized lookup structures after seeing sustained savings beyond construction and update costs. |
| Unsafe code | Keep ordinary Rust safe. Review platform adapters separately. The provided lab forbids unsafe Rust. | Require a justified platform need or measured hot loop, explicit invariants and a safe comparison implementation. |
| Extensions | Start with native inspection of the DOM, matched rules and layout. | Add a permissioned extension host after navigation, scripting and isolation work end to end. |

### How to compare fairly against Chromium

1. **Compare two kinds of costs separately.** Compare engine stages inside a headless test harness where equivalent hooks exist. Compare the visible Dexter application to a full browser when measuring total RAM and input latency. Mixing the two produces a meaningless result.
2. **Fix the inputs.** Record browser and compiler revisions, fonts, scale, content, cache state, display refresh, GPU mode, power plan and other activity. Include a cold open and a warm repeat. Keep original inputs and comparison results separate.
3. **Require equivalent page behavior.** A page with missing script, failed fonts or skipped images must be labeled incomplete. Test a visible result and an interaction where one is expected. Preserve unsupported and failed tests in the denominator.
4. **Keep a mixed corpus.** Start with articles, Urdu and English text, code blocks, image grids and long scrolling. Later include app workloads, multiple tabs, failed requests and repeated navigation. Keep a held-out set for final evaluation.
5. **Catch regressions early.** Store small versioned fixtures and build summaries. Flag regressions that survive reruns and investigate the first affected revision. [Chromium's benchmark process](https://developer.chrome.com/blog/chromium-chronicle-20) provides a useful model.
6. **Delay rankings.** Chrome's [June 2025 account](https://blog.chromium.org/2025/06/) reported a 22% Speedometer 3.1 gain since August 2024 on an Apple M4 MacBook Pro through changes across memory layout, strings, caches and font shaping. That number is unrelated to our measurements. The [JetStream 3 discussion](https://blog.chromium.org/2026/) explains why isolated loops need end-to-end comparisons as well.

**First defensible win.** On the actual i3, open the same supported article with the same fonts, run the same scroll and resize sequence, and return to idle. Publish a correct frame, time to readable text, p95 frame time, CPU seconds, whole-process private memory and memory after close. A win in that workload is worth reporting by name. Do not generalize it to all websites.

## 7. Reproduction and limits

The companion archive contains the Rust source, Cargo profiles, runner, raw data and summaries. Python orchestrates builds and summarizes CSV files. The timed loops use Rust exclusively. No other engine is embedded.

- Linux x86-64 host reporting AMD EPYC 9V74, rustc 1.100.1, LLVM 23.1.5. The host was shared. No CPU pinning or frequency control was assumed.
- Five profiles × 24 cases × three process invocations × 15 recorded samples = 5,400 timed samples. Each case has one unrecorded warm-up per invocation. Profile order rotates. Within a workload, methods run in a deterministic shuffled order. See the raw samples for variability.
- Each CSS trace runs 32 rounds. Very short cases repeat the trace an odd number of times to reduce clock noise. Dividing elapsed time by repeats gives the reported per-trace value. These are warm steady-state estimates. Each repeat continues the previous state. Starting states are reset between samples. No claim is made about cold-cache timing.
- The tests compare the color array after every round across four densities, including nonuniform group boundaries. The timed path verifies final colors outside the timer. Traversal checksums agree. [Rust black_box](https://doc.rust-lang.org/stable/std/hint/fn.black_box.html) is a best-effort compiler barrier. Source, build settings and measurements are available for inspection.
- The range and full methods share a routine. The index and underlying arrays coexist in the lab for controlled comparisons. Reported index bytes describe the additional vector backing capacities only. They exclude vector headers, padding elsewhere and allocator overhead.
- The experiments do not model cache invalidation on a dynamically mutating web DOM, real text shaping, V8, graphics drivers or browser start-up. No live websites were tested. The public Dexter repository was left unchanged.

**Next action.** Carry the compact-node and dirty-range hypotheses into D03 and D04. Keep D01 small. Decide whether to keep either optimization only after it passes real fixture, memory, correctness and latency checks.
