# Performance and resource use

[Project home](../README.md) · [Test inputs](../testing/README.md) · [Decisions](../decisions/README.md)

**Baseline pending.** No Dexter executable exists yet. The engineering goal is low latency, low memory and low idle CPU while displaying the intended page correctly.

## Machines and workloads

The reference machine is a third-generation Intel Core i3 with 6 GB RAM, integrated graphics and no dedicated GPU. Record the actual CPU model, storage, OS build, display scale, power mode and drivers during a run. Windows x64 is the first platform. A VPS is useful for repeated compatibility tests but cannot establish how scrolling feels on this PC.

Begin with the local acceptance page, its long variant and a blank document. Later add image-heavy pages, script-driven updates, background tabs and a repeated open/close cycle. Keep workload revisions stable. Separate CPU, GPU and automatic mode runs. An unsupported test has no performance score.

## What to measure

| Metric | Definition for the report |
| --- | --- |
| Launch latency | Process start to first correctly presented content. Separate first launch after a defined reset from warm relaunches |
| Engine time | Parse, style, layout and paint durations for identical in-memory input. Exclude window startup and network time |
| Memory | Whole application process tree, with private bytes and working set reported separately. Record baseline, peak, settled and after close. Identify shared memory accounting |
| Idle CPU | CPU time across the process tree during a fixed quiet interval, divided by elapsed time. Report in percentages of one logical CPU and record the interval |
| Responsiveness | Input to presented update, frame-time median and 95th percentile, and frames missing the display deadline |
| Disk and download size | Measure compressed download, installed files, empty profile and populated cache separately |
| Stability | Crashes, hangs, failed frames and memory retained across repeated navigation and close cycles |

## First measurement protocol

1. Record build revision, release profile, toolchain, flags and all hardware details. Keep fixtures, viewport, fonts and power settings identical across comparisons.
2. Run the functional assertions first. Retain failures in the report. A missing paragraph invalidates that run as a speed comparison.
3. For a proposed first baseline, collect one warm-up and 20 measured warm launches. Report cold launches separately with reset procedure and sample count. Keep raw timings and report median, range and outliers.
4. After settling for 10 seconds, leave the static page untouched for 60 seconds. Record CPU time, memory and redraw count. Then scroll the same distance over the same interval and record frame times.
5. Repeat open, resize and close cycles. Compare retained memory after the same number of cycles and investigate sustained growth. A single high peak alone does not prove a leak.
6. Compare changes against the previous revision. Use Chrome, Firefox or Edge as external references only for equivalent work, with recorded versions and settings. Include full browser overhead on both sides of a browser comparison.
7. Keep correctness checks, raw data and the summary together. Record any meaningful regression in setup time, memory, size or compatibility alongside speed gains.

## Repeated use on a low-memory machine

Alternate one large local document with 20 small ones in the same process. After each replacement record live nodes, retained capacities and any outstanding work. Compare the starting state, peak and settled state. Distinguish reachable allocations from allocator retention and resident memory. A high working set alone cannot identify a leak. At D06 record maximum allocated raster bytes for a tall page at fixed viewport size. At D07 count redraws over 60 quiet seconds after a 10-second settling period.

Use the [memory review](../research/memory/README.md) and [Rust experiments](../research/rust/README.md) to select comparisons. Measure the submitted build independently before making any speed or memory claim.

## Early ideas to evaluate

The original brainstorming included cold launch under 250 ms, blank browser memory under 50 MB, idle CPU below 0.5% of one logical CPU, a 2–10 MB prototype and a compressed full browser below 50 MB. These are **unvalidated ideas**. They are neither release criteria nor measurements. Revisit them after a representative baseline. A 60 Hz display gives about 16.7 ms per frame. A 144 Hz display gives about 6.9 ms. Test each target on appropriate hardware.

Prioritize avoiding unnecessary work, limiting decoded resource caches and sleeping when idle. Measure incremental layout and repainting before pursuing SIMD, more threads or GPU-specific optimizations. Never remove security checks or required page behavior to win a benchmark.

## Blank report

| Build and platform | Workload and mode | Correctness | Samples | Median and tail | Peak and settled memory | Idle CPU | Limitations |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Pending | Pending | Untested | 0 | — | — | — | No build |
