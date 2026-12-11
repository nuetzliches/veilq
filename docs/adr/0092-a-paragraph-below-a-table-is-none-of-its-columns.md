# ADR-0092: A paragraph below a table is none of its columns

- **Status:** Accepted (review card, five points, approved by the owner in the conversation, 2026-12-11; its second point dropped by the owner after measuring)
- **Date:** 2026-12-11
- **Deciders:** project owner
- **Related:** [ADR-0047](0047-a-name-found-once-is-found-wherever-the-file-names-it.md), [ADR-0090](0090-a-pictures-column-with-personal-data-is-filled-whole.md)

## Context

ADR-0090 fills a picture's column with personal data whole. A table there
is a run of at least three rows of two or more cells; a column is a head's
cell and the cells below it aligned with it on the left, the middle or the
right.

On a screenshot of a mail in a downstream legal application that filled 23
cells, none of them with personal data. The mail set a small table of fees
(labels left, amounts right) above justified paragraphs, each beside an
icon OCR read as a cell, and further down a logo. So:

- Every paragraph row had two cells, and the table ran on to the logo.
- A paragraph, justified from the labels' left to the amounts' right,
  stood aligned with both columns and counted to both.
- A word the names of the file (ADR-0047) took for a name stood in three
  paragraphs: both columns reached the policy's share, and the labels, the
  amounts, the paragraphs and the logo were filled.

## Decision

1. **A cell reaching under two or more of the head's cells belongs to no
   column:** it is neither counted nor filled. In a grid a cell stands
   under one head.
2. **A grid is filled as before.** A row of a single cell ends the table,
   as before; a cell under one head's cell counts to its column, as before.
3. **Measured:** the corpus draws a mail's statement of fees with
   justified paragraphs below it that name the staff, `de/png/fees`
   (made-up values). Under ADR-0090 alone it filled seven cells there, on
   every seed; now none.

The card also ended a table at a row more than two lines' height below the
row before. Measured, that cut the handwritten forms of the corpus (labels
left, values right, rows far apart) into rows of their own: eight values
over seed 1 and the held-out seeds 7001 to 7005 (seven phone numbers and
an IBAN, misread as handwriting) lost the cover only their column gave
them. The screenshot needed the first point alone; the owner dropped the
second.

## Consequences

- The screenshot: 23 cells filled by the detector `column`, now none; all
  other findings unchanged.
- A table whose cells span its columns (a grouping row of two cells, a
  note across a grid) no longer adds them to a column.
- A word the names of a file take for a name wrongly is a matter of its
  own; here it no longer spreads over a table.

## Enforced by

- `crates/veilq-core/src/visual.rs` (`column_fills`), test
  `a_paragraph_below_a_table_is_none_of_its_columns`
