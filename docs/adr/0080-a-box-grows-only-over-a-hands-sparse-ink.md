# ADR-0080: A box grows only over a hand's sparse ink

- **Status:** Accepted (review card, four points, approved by the owner in the conversation, 2026-12-02)
- **Date:** 2026-12-02
- **Deciders:** project owner
- **Related:** #59, [ADR-0051](0051-file-numbers-by-their-label-cut-names-and-boxes-that-grow.md), [ADR-0060](0060-a-line-read-badly-is-read-again-as-handwriting.md)

## Context

A hand's loops and tails reach past the box OCR finds for its line, so
every box in a picture grows up and down while its edge row cuts ink, up to
half its height each way (#59). A row counted as ink when one pixel in it
lay far enough from the box's most common colour.

On a real screenshot of a news page that rule fired where no hand was: a
headline set on a photo and the labels under a row of icons. Every row of a
photo, and the rows of an icon above a label, hold such a pixel, so their
boxes grew by half their height each way. The box of a name in the
headline's second line was 69 pixels high instead of about 35 and covered
the line above; the labels' boxes reached into their icons (40 pixels for
12-pixel text).

## Decision

1. **A row counts as a hand's ink only when it is sparse:** some ink, and at
   most half the box's width. A row more than half of which is ink is an
   icon, a photo or a panel, and the box stops growing there.
2. **The rule still applies to every box,** not only to lines read again as
   handwriting: the printed reading reads handwritten values too.
3. **The margin of ADR-0051 is unchanged.** It still reaches a letter of a
   neighbouring word beside a short value; that is the margin's trade.

## Consequences

- On the reported screenshot the headline's box is the line's again
  (35 pixels) and the line above stays readable; the labels' boxes keep
  to the text (20 pixels) and leave the icons.
- A hand's tail that crosses a dense background (a signature over a
  coloured stamp) no longer grows its box. The signature detector fills
  such strokes on its own; the handwriting gate passes over the held-out
  seeds.

## Enforced by

- `crates/veilq-core/src/visual.rs` (`to_ink`), tests
  `a_box_that_cuts_ink_grows_until_the_ink_ends`,
  `a_box_beside_an_icon_or_on_a_photo_keeps_its_height`
- the handwriting gate (`eval/gate-handwriting.toml`) with the held-out
  seeds in CI
