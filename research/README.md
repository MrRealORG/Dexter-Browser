# Research for Dexter Engine

[Start here](../START-HERE.md) · [Task board](../roadmap/README.md) · [44 proposed checks](regression-cases.csv)

These reviews were written against the [original documentation](https://github.com/MrRealORG/Dexter-Browser/tree/f0b6d627d1bf534af3099a3971dc48823132063a). Follow the current task board for scope and the [acceptance page](../testing/README.md) for expected behavior. The reviews explain the engineering choices and link to primary sources. Their lab measurements do not establish Dexter's speed, size or RAM usage.

| Review | Question | First practical application |
| --- | --- | --- |
| [01 · Engine development and Ladybird](engine/README.md) | How do we catch a wrong result before it reaches the screen? | Inspect each stage. Separate document mode, malformed input, line breaks and pixel checks |
| [02 · Low memory on older PCs](memory/README.md) | What stays alive after a large page closes? | Count live documents, reserved buffer capacity and outstanding work. Repeat a large load followed by small loads |
| [03 · Chromium and Rust](rust/README.md) | Which optimizations are worth testing in our own implementation? | Start with a simple reference path. Compare storage, text handling, changed regions and compiler profiles under the same workload |

## Use the case IDs

The [CSV](regression-cases.csv) combines the two original checklists. Preserve each ID in test names or review notes. A stage indicates the earliest useful design review. A test requiring an absent feature stays deferred until the feature exists. Keep results per build in [independent reports](../testing/reports/README.md).

| Delivery | First checks | Conditional follow-up |
| --- | --- | --- |
| A · D01–D03 | R01–R04 cover offline startup, doctypes, tree construction and depth limits | R25–R27 cover pending work, reused handles and allocation retention. Check relevant paths only |
| B · D04–D06 | R05–R13 cover style, wrapping, geometry, text runs, bounded paint and recovery | R28–R31 cover style changes, font caches, long pages and tiling. Defer complex text or tiles until implemented |
| C · D07 | R14–R15 and R32 cover idle time, scaling and window events | Record actual Windows and display settings |
| D · D08 | R16 covers repeated loads and closes | R33 applies when pressure handling exists |
| Later | R17–R24 and R34–R44 | Select by implemented feature, including portable CPU paths, images, scripting, browser UI and the VPS pilot |

Do not build a scheduler, GPU path or font cache solely to satisfy a proposed case. If a design removes a failure mode, explain the reason in the report. For example, a parser with no reusable handles may have no slot-reuse path for R26.

## Companion material

The offline package keeps the three original experiments in separate archives under the sibling folder named research-kits. The lab manifests, sample data and test counts belong to the experiments. Work only in Dexter-Browser for implementation. Return only the updated project folder and build notes to the tester.
