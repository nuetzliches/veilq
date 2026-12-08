# ADR-0087: Precision counts each truth once

- **Status:** Accepted (review card, four points, approved by the owner in the conversation, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner
- **Related:** [ADR-0013](0013-a-synthetic-corpus-with-truth-and-golden-outputs-gates-recall.md), [ADR-0070](0070-the-patches-of-the-detection-are-listed-switchable-and-measured-per-profile.md), #161

## Context

`veilq-eval check` measured precision as one minus the false findings over
all findings. Every box counted: three boxes on one name (its given name,
its surname, the whole) were three right findings. A change that took one
of them away, filling nothing less and adding no false finding, lowered
precision. Measured on ADR-0086's change, `de/png/portal` and `de/png/desk`
fell below their floors with the same false findings and the same recall
on every seed.

## Decision

1. **Precision is `1 − false / (false + hit)`**, where `hit` counts the
   truths at least one finding touches, each once however many boxes lie
   on it, and `false` counts each finding no truth explains, as before.
   The same for the totals, each profile, and the measure were the marked
   findings dropped (ADR-0078).
2. **The floors move to what `main` reaches with it**, the lowest over
   seed 1 and the held-out seeds 7001 to 7005, over scan, redaction and
   redaction with `--drop`, per profile and for the totals, rounded down
   to the second decimal. A floor that `main` exceeds stays where it was.
3. **The table shows the new precision;** `fp/file`, the false findings
   per document, stays beside it and does not depend on the formula.

## Consequences

- A change that only removes a box lying on a truth already hit changes
  no precision.
- A finding that touches two truths counts both, so the measure can rise
  above the old one where one long box covers several values.

## Enforced by

- `crates/veilq-eval/src/check.rs` (`precision`, `Stat::hit`,
  `ProfileStat::hit`), test
  `precision_counts_a_truth_once_however_many_boxes_lie_on_it`
- `eval/gate.toml`, `eval/gate-ner.toml`, `eval/gate-handwriting.toml`
