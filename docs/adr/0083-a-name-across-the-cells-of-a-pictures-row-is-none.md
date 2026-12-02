# ADR-0083: A name across the cells of a picture's row is none

- **Status:** Accepted (review card, five points, approved by the owner in the conversation, 2026-12-02)
- **Date:** 2026-12-02
- **Deciders:** project owner
- **Related:** #161, #175, [ADR-0047](0047-a-name-found-once-is-found-wherever-the-file-names-it.md)

## Context

A picture is read twice: each line OCR reads on its own, with its
neighbours as context, and the page as one text. The page joins the
cells of a row with two spaces (`visual::page`); OCR joins the words of
one line with one. On a real news start page the name model read a row of
shortcut labels under their icons as one name across two cells, and the
file's names then filled each label wherever it stood. The profile
`de/png/portal` reproduces it: `Planwerk  Lumio  Merle  Tavon` gave a name
of three labels; read alone, no label was one.

## Decision

1. **In a picture's page, a name (`PERSON`) whose span holds the gap
   between two cells of a row is no candidate.** It is taken out before the
   policy decides, so it claims no span from a shorter candidate inside it.
   Each cell is still read as a line of its own and decided there. Other
   types stay as they are: the card's first measurement applied the rule to
   every type, and recall of addresses fell from at least 0.98 to about
   0.62 on the corpus and every held-out seed, a street and its town
   standing in two cells of one row. The owner chose names only.
2. **It learns no name of the file:** only kept findings teach the list.
3. **The explanation lists it** with the verdict `cells` ("across the cells
   of a row"), so `scan --explain` and the UI still show what was read.
4. Text that is no picture's is unchanged: two spaces there are no cell
   boundary.

## Consequences

- On `de/png/portal` the labels' false name and what the file's names
  repeated of it are gone; the classes the card left open (a noun that
  means a person, a product named like a person, a word after a hyphen)
  remain for the learned structure (#161).
- A name split over two cells of a row (surname and given name in columns
  of their own) is found per cell or not at all; the gate's recall floors
  over the corpus and the held-out seeds hold.

## Enforced by

- `crates/veilq-core/src/engine.rs` (`decisions`), test
  `a_find_across_the_cells_of_a_pictures_row_is_none_and_learns_no_name`
- `crates/veilq-core/src/detect/mod.rs` (`Verdict::Cells`, `CELL_GAP`)
- `eval/gate-ner.toml`, profile `de/png/portal`
