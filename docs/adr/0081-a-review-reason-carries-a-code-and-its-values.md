# ADR-0081: A review reason carries a code and its values

- **Status:** Accepted (review card, five points, approved by the owner in the conversation, 2026-12-02)
- **Date:** 2026-12-02
- **Deciders:** project owner
- **Related:** [ADR-0002](0002-a-finding-never-carries-the-value.md), [ADR-0046](0046-one-threshold-for-one-run-from-a-slider-or-a-flag.md), [ADR-0078](0078-marked-findings-may-be-dropped-per-class-by-the-policy.md)

## Context

The report says why a person should look at the output in
`review_reasons`: one English sentence each, some with numbers, a type or a
place filled in. The UI speaks German or English, but it can only show
these sentences as they are, so a German UI showed a German heading over
English sentences. One of them gave a place as "18x11 at 1142,84", which
says nothing to a person looking at a picture. About twenty kinds of
reason come from the engine, pictures, the decider, documents, mails, PDFs
and the Markdown marker.

## Decision

1. **The report gains `review_notes`:** one note per sentence of
   `review_reasons`, in its order, `{code, values}`. `review_reasons` stays
   as it is, in English, for the CLI and scripts. The field is an addition
   to `schema/report.schema.json`; the report's version stays 1.
2. **One stable code per kind of reason** (`faces_found`, `weak_lines`,
   `decider_marked`, … 22 in all, `REVIEW_CODES`), listed as the schema's
   enum of `code`. The values are counts, percentages, an entity type, a
   part's name and a place in a picture (`x`, `y`, `width`, `height`,
   `frame`), never a value read from the input. A container that takes a
   part's reasons names the part in their notes.
3. **The UI says a reason by its code** in the language in use, with a
   message for a count of one apart. A code it does not know (a newer
   veilq) shows the English sentence, so nothing is hidden.
4. **"Show" frames a place:** a reason that names a place on a still image
   or on a PDF page the panes show gets a button that zooms to the
   picture's own size, scrolls both panes to the place, frames it and dims
   the rest. A second click takes it away. A place in a part of a document
   or mail is not offered, since its picture is not shown as such.
5. **Checked mechanically:** every reason is made from a code
   (`Reason::new`, which panics on an unknown code in a debug build), the
   report keeps sentences and notes in step (`Report::set_reasons`,
   `add_reason`), the schema test fixes the list of codes, and a UI test
   asks a German and an English message for every code of the schema.

## Consequences

- A German UI shows every reason in German; the CLI's output is unchanged.
- A new kind of reason needs its code in `REVIEW_CODES`, the schema and
  both message catalogues, or a test fails.
- A reader with `deny_unknown_fields` on the report (veilq's own Rust type)
  reads reports of older versions, which have no `review_notes`; an older
  veilq cannot read a newer report's notes.

## Enforced by

- `crates/veilq-core/src/finding.rs` (`ReviewNote`, `Reason`,
  `REVIEW_CODES`, `Report::reasons`, `set_reasons`, `add_reason`)
- `crates/veilq-core/tests/schema.rs` (`report_schema`)
- `crates/veilq-core/src/visual.rs` (`weak_reason`, `placed`), test
  `a_line_read_badly_is_one_review_reason_per_file`
- `crates/veilq-core/src/engine.rs`, test
  `a_report_lists_dropped_findings_apart_and_counts_doubts_once`
- `ui/src/lib/labels.ts` (`reviewText`, `reviewPlace`), tests in
  `ui/src/lib/i18n.test.ts` ("review notes")
- `ui/src/App.vue` (`showable`, `showPlace`),
  `ui/src/components/ImagePane.vue` (`shown`)
