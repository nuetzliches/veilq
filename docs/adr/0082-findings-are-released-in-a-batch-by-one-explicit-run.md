# ADR-0082: Findings are released in a batch, by one explicit run

- **Status:** Accepted (review card, six points, approved by the owner in the conversation, 2026-12-02)
- **Date:** 2026-12-02
- **Deciders:** project owner
- **Related:** #34, [ADR-0002](0002-a-finding-never-carries-the-value.md), [ADR-0076](0076-the-learned-heads-data-values-in-a-pictures-truth-and-measures-per-candidate.md)

## Context

In the UI, "No personal data: release here" marks one finding (#34): the
mark is kept as a case, its rules are proposed and the document runs again
at once. A screenshot with a dozen findings that are no personal data (words
of a user interface, a product's name) took a dozen runs, each a few seconds
of OCR, and a dozen rule proposals.

## Decision

1. **Findings are put aside first:** in the findings list a box beside each
   releasable finding, Ctrl (Cmd) + click on a row, Shift + click for a
   range from the last one clicked. Their boxes in the picture are dashed,
   their names struck through.
2. **One explicit command applies them:** "Redact again (n)" releases every
   finding put aside in one run. "Discard" drops the batch.
3. **Nothing goes out half released:** while findings are put aside, Copy,
   Save and Ctrl+C are disabled and the output pane says why; a new run
   empties the batch.
4. **Cases and rules once per batch:** "Redact again" keeps a case per
   finding and asks for the rules of each mark; the proposals show one after
   the other as each is adopted or closed, a value proposed once.
5. **Every finding of a value at once:** "All n of this value" puts aside
   every releasable finding of the same value. In text the UI knows a
   finding's value from its span. On a still image a finding carries no
   value (ADR-0002); the UI takes it from the explanation the run returns,
   whose candidates carry their box (`box.*`, ADR-0076): the candidate of
   the finding's type whose box has its middle inside the finding's box. On
   a PDF page or a part of a document no value is known, and the finding is
   put aside alone.
6. **The single release stays a shortcut:** with nothing put aside it
   releases at once, as before; with findings put aside it puts the finding
   aside too.

## Consequences

- Twelve releases are one run instead of twelve.
- The value of a finding in a picture is matched in the browser from the
  explanation, which stays on the machine like the rest of `veilq ui`.
  The engine is unchanged.
- A value read differently in two places (one letter off) is two values:
  the second is put aside by hand.

## Enforced by

- `ui/src/lib/batch.ts` (`releaseMark`, `findingValues`, `sameAs`,
  `toggle`), tests in `ui/src/lib/batch.test.ts`
- `ui/src/App.vue` (`aside`, `putAside`, `putAsideSame`, `releaseAside`,
  `addMarks`, `offerRules`, the guards in `copyOutput` and
  `downloadOutput`), `ui/src/components/FindingsPanel.vue`,
  `ui/src/components/ImagePane.vue` (`aside`)
