# Independent test report

**Blank form.** Save the filled report separately as QA-[delivery ID].md. Identify the exact source under test. This template does not indicate that a build passed.

[Review cycle](../../handoff/README.md) · [Acceptance cases](../README.md) · [Regression matrix](../../research/regression-cases.csv)

## Scope and verdict

| Field | Reviewer fills in |
| --- | --- |
| Delivery ID, commit or archive SHA-256 | |
| Tasks, feature scope and excluded checks | |
| OS, hardware, toolchain and build profile | |
| Overall verdict and reason | |
| Previous review and unresolved finding IDs | |

Use **Pass** when required checks for the stated scope passed, **Needs fixes** for a reproducible defect, **Blocked** when the required environment or material is missing, and **Partial** when only part of the requested scope could be verified. Report failed behavior even when additional checks are blocked. Record what was never exercised.

## Evidence

| Case ID | Reproduction or command | Expected | Observed and exit code | Outcome |
| --- | --- | --- | --- | --- |
| | | | | |

Include the builder's checks, at least one independently varied input and a failure or boundary case. Record where a test is deferred because a feature belongs to a later milestone. Preserve evidence of skipped Windows and hardware tests. Compare identical work when reporting timing.

## One entry per finding

- **Identifier and severity** — Keep IDs stable across retries, for example QA-A-001. Use blocking, major or minor and state the impact.
- **Reproduction** — Give the smallest safe input, precise command, environment and sequence of events.
- **Expected and observed** — State the rule, actual behavior, failure frequency and first affected stage if known.
- **Evidence** — Attach a minimal fixture or redacted log. Separate observations from suspected causes.
- **Acceptance on retest** — State the check that will demonstrate a fix, plus an adjacent case that must keep working.

## Return to the builder

List open IDs in priority order, fixes independently confirmed, missing evidence and the next verification action. Return this report with any new QA cases. The implementation source stays unchanged.
