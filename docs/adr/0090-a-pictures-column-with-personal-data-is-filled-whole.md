# ADR-0090: A picture's column with personal data is filled whole

- **Status:** Accepted (review card, seven points, approved by the owner in the conversation, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner
- **Related:** [ADR-0083](0083-a-name-across-the-cells-of-a-pictures-row-is-none.md), [ADR-0088](0088-a-column-with-personal-data-is-filled-whole.md), [ADR-0089](0089-a-spreadsheets-column-with-personal-data-is-filled-whole.md)

## Context

The case behind ADR-0088 was a screenshot: an account's bookings in an
application's grid, whose subject column named the other party in most
rows, the detectors finding some of them. ADR-0088 and ADR-0089 fill such
a column in text tables and spreadsheets. A picture has no columns of its
own; veilq already groups its OCR lines into cells (a wrapped cell's lines
stacked) and rows to read it.

## Decision

1. **A table** is a run of at least three rows of the page, each of two
   or more cells; its first row is the head.
2. **A column** is a cell of the head and the cells below it that overlap
   it and stand aligned with it on the left, the middle or the right
   within a line's height.
3. **The rule of ADR-0088:** a column at least `min_cells` and
   `min_share` of whose cells below the head hold a finding of its types
   (a finding's box on one of the cell's lines) is sensitive; the policy's
   `[tables]` applies. It holds for every picture veilq reads: PNG, JPEG,
   GIF, a PDF's pages and pictures in Office files and mails.
4. **The boxes of each cell below the head are filled,** every line of a
   wrapped cell, each cell a finding of the detector `column`, as the type
   of its own longest finding there or the column's most frequent type. A
   cell its own findings cover already is left to them. The head stays. A
   cell OCR did not read has no box and stays; the review reason for lines
   read badly is as before.
5. **Measured:** the corpus draws an account's bookings in a grid,
   `de/png/bookings` (made-up values); a `column` finding no truth
   explains counts apart (`fills`, ADR-0088).

## Consequences

- A page set in columns or tiles (a news portal, a desk, a window) can
  read as a table and have more filled; the gate's picture profiles show
  it as fills.
- The real screenshot was at hand only redacted: the change is checked on
  the corpus only.

## Enforced by

- `crates/veilq-core/src/visual.rs` (`rows`, `column_fills`,
  `candidates`), test `a_pictures_column_with_personal_data_is_filled_whole`
