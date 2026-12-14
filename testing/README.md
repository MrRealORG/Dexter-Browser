# Testing and compatibility

[Project home](../README.md) · [Engine stages](../engine/README.md) · [Performance measurements](../performance/README.md)

Use local, deterministic cases for changes to the engine. A separate, later VPS study will measure what happens on real sites. No tests or VPS jobs have been implemented or run.

## First acceptance case for D02–D08

Save this as a local test fixture when D02 begins. There must be no network dependency. Keep a plain text expectation next to the page so a reviewer can check the math independently.

```html
<html><head><style>
body { margin: 0; padding: 16px; background-color: #ffffff; color: #142332;
       font-family: monospace; font-size: 16px; line-height: 16px; }
.band { height: 16px; background-color: #106a55; }
div { background-color: #ff0000; }
p { margin: 0; }
</style></head><body><div class="band"></div><p>one two three four five six seven eight</p></body></html>
```

Use deterministic test metrics of 8 CSS pixels per character including spaces, a 16-pixel line box and device scale one. Break only at spaces. Remove spaces at line edges. Ignore whitespace outside visible body content. The native font can have different metrics, so test exact line-count expectations with the deterministic provider.

| Observation | 240 × 120 viewport | 128 × 120 viewport |
| --- | --- | --- |
| Content width | 208 px, 26 characters | 96 px, 12 characters |
| Band rectangle, right and bottom exclusive | (16, 16) to (224, 32) | (16, 16) to (112, 32) |
| Line starts on y axis | 32, 48 | 32, 48, 64, 80 |
| Lines, separated here by a slash | one two three four five / six seven eight | one two / three four / five six / seven eight |
| Paragraph height | 32 px | 64 px |

Check the following independently.

1. The document contains one paragraph with all eight words. No stylesheet text or tag names appear in the output.
2. The class selector wins. Pixel (20, 20) is opaque green #106a55 and (4, 4) is opaque white. A red band indicates a cascade bug.
3. Text inherits #142332. Verify non-background pixels in each line box using a deterministic glyph provider. Check readable text visually in the native host.
4. Render wide, narrow, then wide. With fixed inputs, the last wide frame must equal the first. Change the class color and paragraph content in separate tests to catch hard-coded output.
5. For a long variant repeat the paragraph 40 times and append a final paragraph reading “End of page”. At the top the marker is offscreen. At maximum scroll it is visible. Scrolling beyond either boundary clamps the offset. Scrolling back restores the first frame.
6. Check an empty page, missing end tag, unsupported property next to a valid one, deeply nested input and impossible surface size. Expect bounded behavior and a documented error or recovery result.

## Growing the suite

Use small regression cases for every fixed bug. Add relevant Web Platform Tests as support grows. Record suite revision, chosen tests, skips and expected failures. For visual comparisons, pin fonts, locale, viewport, scale, content and animation state. Inspect differences against the expected behavior. Another browser's screenshot is useful evidence, not an automatic verdict.

## Later 100,000+ site study

The unit of coverage is a distinct site under a documented grouping rule. Keep requested URLs, unique sites and completed attempts as separate counts. Fix the site list and its version before a run. Prefer permitted snapshots and controlled test pages for repeatable comparisons.

| Sample | Purpose | Condition for expanding |
| --- | --- | --- |
| 100 sites | Manually check classifications | Review every failure and a sample of passes |
| 1,000 sites | Exercise timeouts, cost accounting and resume behavior | Interrupt and resume without counting a site twice |
| 10,000 sites | Find repeated failure patterns | Group errors and create small local repro cases |
| 100,000+ sites | Estimate coverage across the selected sample | Report sampling bias, missing data and separate functional outcomes |

### Run policy

- Start with controlled origins. Only include permitted public pages in a live study. Respect site policies, robots directives and rate limits. Stop on access challenges. No sign-ins, purchases, form submissions or attempts to bypass blocks.
- Use isolated disposable workers with fresh profiles, bounded time and memory, restricted outbound access and no personal credentials. Apply the [security checklist](../security/README.md) first.
- Begin with one worker. Measure bytes, wall time, CPU time, memory and storage per attempt before choosing concurrency and a cost ceiling. Pause on abnormal errors or pressure. Back off on service errors or rate limiting.
- Save progress using a run ID, site ID and attempt number. Preserve retries as attempts. Never silently turn a timeout into a first-pass success.
- Check networking, visible content, layout and an agreed read-only interaction separately. A page returning HTTP 200 may still be blank or unusable. Mark untested interactions as untested.

### Minimum record per attempt

| Group | Fields |
| --- | --- |
| Reproduction | Run ID, engine revision, environment, renderer, viewport, corpus revision, site ID, attempt, timestamp |
| Outcomes | Access result, first visible content, layout check, interaction check, timeout or crash stage, reason |
| Cost | Elapsed time, first content time, CPU time, peak process-tree memory, transferred bytes |
| Review | Redacted diagnostic or local fixture ID, expected behavior, triage status |

Report total attempted sites, eligible sites, blocked sites, failures, unknowns and passes. Publish the numerator and denominator for each percentage, including the size of the interaction-tested subset. Keep per-site records private when needed and remove sensitive URL data. A sample cannot establish universal compatibility.
