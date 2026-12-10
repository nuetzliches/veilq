# ADR-0091: A line two readings agree on is read, and an icon is no line

- **Status:** Accepted (review card, five points, approved by the owner in the conversation, 2026-12-10)
- **Date:** 2026-12-10
- **Deciders:** project owner
- **Related:** [ADR-0045](0045-text-read-badly-is-reviewed-filled-or-stops-the-run.md), [ADR-0059](0059-a-files-values-firms-as-parties-and-lines-cut-by-the-edge.md), [ADR-0067](0067-a-line-read-badly-is-read-again-in-black-and-white.md), [ADR-0072](0072-a-second-reading-as-handwriting-near-the-first-and-a-cut-line-over-ink.md)

## Context

Under the purpose `legal` (`[picture] low_confidence = "box"`, ADR-0045)
veilq fills every line OCR read a letter or digit of below 0.7. On a
screenshot of a downstream legal application that filled seventeen lines,
thirteen of them no doubt at all:

- Icons (a flag, arrows, the icons of a tool bar) read as one or two
  letters or digits, a different pair by each reading.
- Lines read well but for one letter: a row highlighted as selected, an
  entry's code, columns of initials. Their second reading, in black and
  white (ADR-0067) or as handwriting, came back 0 to 1/8 apart from the
  first in letters and digits.

The rest were a row of five icons and small print in a mail's footer that
both readings read differently: text read badly indeed.

## Decision

1. **A line of fewer than three letters and digits is read badly nowhere**
   (`ocr::LETTERS`). Such a line holds no personal data; the rule for a
   line of one character is widened to two.
2. **A second reading confirms a line** (`Line::confirmed`): when the line's
   reading in black and white or as handwriting comes within 0.15 of it
   (`ocr::NEAR`), in letters and digits with case aside. A confirmed line
   is read: it is neither filled nor noted for review. Both readings are
   still read by the detectors, as before.
3. **What is left of a cut line is filled as before** (ADR-0059), whatever
   its readings or length.
4. **The OCR step says whether a line is read** (`Line::weak`,
   `Line::unread`); the policy's `low_confidence` alone decides what
   happens to one that is not.
5. **Measured:** the corpus draws a case file's journal with a tool bar of
   icons, a column of icons and a highlighted row, `de/png/journal`
   (made-up values).

## Consequences

- Under `legal`, the pictures of the corpus over seed 1 and the held-out
  seeds 7001 to 7005 had 118 lines filled as read badly, now 78; no truth
  lost its box. The screenshot: 17, now 4 (the row of icons and the
  footer's small print).

- Two readings that misread a line alike leave it unfilled. What the
  detectors find in either reading is filled all the same.
- A row of icons read as several letters, apart in each reading, is still
  filled under `legal`.

## Enforced by

- `crates/veilq-core/src/ocr.rs` (`Line::weak`, `Line::read_badly`,
  `Line::near`, `Line::unread`, `read_edges`)
- `crates/veilq-core/src/visual.rs` (`unread`), test
  `an_icon_or_a_line_two_readings_agree_on_is_not_filled_as_unread`
