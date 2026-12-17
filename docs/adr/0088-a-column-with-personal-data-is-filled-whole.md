# ADR-0088: A column with personal data is filled whole

- **Status:** Accepted (review card, approved by the owner in the conversation, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner
- **Related:** [ADR-0047](0047-a-name-found-once-is-found-wherever-the-file-names-it.md), [ADR-0083](0083-a-name-across-the-cells-of-a-pictures-row-is-none.md), [ADR-0087](0087-precision-counts-each-truth-once.md)

## Context

A redacted screenshot of an account's bookings showed a subject column in
which most cells named the other party, some in capitals after a mandate's
number; the detectors found some of them and missed the rest. A table says
more than a text: when a column holds personal data in many of its rows,
the other rows of that column very likely do too, in a form no detector
reads. The same holds for an export as CSV or JSON.

## Decision

1. **A column is sensitive** when at least `min_cells` (2) and at least
   `min_share` (a third, 0.34) of its non-empty cells below the head hold a
   finding of `PERSON`, `ADDRESS`, `EMAIL_ADDRESS`, `PHONE_NUMBER`,
   `IBAN_CODE`, `DATE_OF_BIRTH`, `CUSTOMER_NUMBER` or `COURT_FILE_NUMBER`.
   A CSV or TSV column is its number; a JSON value's column is its pointer
   with each array index as `*` (`/3/kontakt` and `/7/kontakt` are one); an
   NDJSON line is a row. An object's keys are no cells, and their findings
   count for no column. A finding the policy drops (`[decider] drop`) or
   the decider marks as likely no personal data does not count.
2. **Every non-empty cell of a sensitive column is filled whole**, each its
   own finding of the detector `column` at confidence 1.0. The head stays.
   A cell takes the type of its own longest finding of those types, else
   the column's most frequent type; a finding of any type that covers the
   cell already stays as it is. A value the policy allows (`allow`, which a
   release in the UI joins) stays.
3. **On for all purposes.** The policy's `[tables]` turns it off
   (`whole_column = false`) and sets `min_cells` and `min_share`; a share
   outside (0, 1] or no cells is an error.
4. **A table is read whole** before its first cell is written: it is
   scanned once to find the sensitive columns, then run again. A large CSV
   is held in memory for that. NDJSON read from stdin is the exception: a
   log piped through veilq is written line by line as it comes, and no
   column is filled whole (`Engine::streamed`).
5. **Measured apart.** `veilq-eval check` counts a `column` finding that no
   truth explains in its own column (`fills`), not as a false finding: the
   filling is meant. A detector's false findings count as before. The
   corpus has an account's bookings, `de/csv/bookings`, with made-up
   values, measured apart (ADR-0070) at what this change reaches: names in
   capitals no detector reads fill too little of a column on a seed with
   many bank fees (recall 0.17 on 7001, 1.0 on the others).

Spreadsheets (XLSX, ODS) follow in a change of their own with the same
threshold; pictures, whose columns would come from the boxes' alignment
under a head row, need a card of their own.

## Consequences

- More is filled: a note column in which a third of the rows name someone
  is filled whole, `keine Besonderheiten` included. That is the intent; it
  shows as `fills` in the evaluation.
- A column the detectors find in fewer than a third of its cells is left
  as it was: without a name model, names in capitals in a subject are found
  in too few cells (`de/csv/bookings` on seed 7001).
- A CSV is no longer written while it is read; nor is an NDJSON file, but
  NDJSON from stdin is.

## Enforced by

- `crates/veilq-core/src/engine.rs` (`sensitive_columns`, `table_cells`,
  `json_column`, `Segment::column_key`, `emit`), tests
  `a_column_with_personal_data_is_filled_whole`,
  `a_column_below_the_share_keeps_its_cells`,
  `a_column_fill_leaves_an_allowed_value_and_a_cell_a_finding_covers`,
  `an_objects_keys_make_no_column`,
  `findings_dropped_or_likely_false_make_no_column`,
  `a_streamed_table_is_written_as_it_comes`
- `crates/veilq/src/main.rs` (`run_any`: NDJSON from stdin streamed)
- `crates/veilq-core/src/policy.rs` (`Tables`)
- `crates/veilq-eval/src/check.rs` (`Document::score`), test
  `a_cell_filled_for_its_column_is_counted_apart`
