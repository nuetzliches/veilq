# ADR-0089: A spreadsheet's column with personal data is filled whole

- **Status:** Accepted (follow-up of the review card of ADR-0088, approved by the owner in the conversation, 2026-12-08; formulas and shared strings decided by the owner, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner
- **Related:** [ADR-0088](0088-a-column-with-personal-data-is-filled-whole.md), #129

## Context

ADR-0088 fills a column with personal data whole in CSV, TSV, JSON and
NDJSON and left spreadsheets to a change of their own with the same
threshold. An XLSX workbook adds two things a text table has not: a cell
may show a shared string that other cells show too, and a cell may hold a
formula that Excel computes again when the file is opened.

## Decision

1. **The same rule per sheet:** a sheet's column at least `min_cells` and
   `min_share` of whose non-empty cells below row 1 hold a finding of the
   types of ADR-0088 is filled whole, row 1 stays. A workbook is scanned
   once to find its columns, then run again; the policy's `[tables]`
   applies as it is.
2. **Only the cell:** a cell to fill becomes an inline string with its
   placeholder or stand-in. A shared string it showed stays where other
   cells show it (`folgt` in a status column); one that only cells filled
   so showed is filled whole in `sharedStrings.xml` too, or the value
   would stay in the file in clear (review before 0.11.0).
3. **A formula is an error (fail closed)** when the column would fill its
   cell: Excel would compute the value again. A formula's cached value
   that its own findings already cover whole is replaced as before.
4. **A cell its own findings cover whole** is left to them, as in
   ADR-0088: a shared string so found is replaced once, everywhere.

## Consequences

- A workbook whose name column holds a formula that builds a name from
  other cells (`=B2&" "&C2`) no longer runs: the formula has to go first.
- The scan's lifted candidates (#129) are counted apart, so the run after
  it counts each once.
- Pictures follow with a card of their own.

## Enforced by

- `crates/veilq-core/src/office.rs` (`process`, `Workbook::columns`,
  `Workbook::sheet`), test `an_xlsx_column_with_personal_data_is_filled_whole`
- `crates/veilq-core/src/engine.rs` (`fill_cell`, `sensitive_columns_by`,
  `scanning_columns`)
