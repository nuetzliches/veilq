# ADR-0086: A word before "Surname, Given" is not learned

- **Status:** Accepted (review card, four points, approved by the owner in the conversation, 2026-12-04)
- **Date:** 2026-12-04
- **Deciders:** project owner
- **Related:** [ADR-0047](0047-a-name-found-once-is-found-wherever-the-file-names-it.md), #161

## Context

The file's names (ADR-0047) learn every word of a person found. A record
view writes a name `Surname, Given` under a heading or after a role, and
the name model takes the word before the surname into the name: a real
screenshot showed `Mandat Albers, Mira`-like headings (values made up
here), and the file's names then filled `Mandat` in `Mandat-Eigenschaften`
and everywhere else. The corpus shows the same with `Sieger Lorenz,
Emilia` in a results list (`de/png/portal`).

## Decision

1. **When a name holds a comma, or is followed by one and then by a lone
   given name found as a name of its own** (`Sieger Brandt, Jonas`), the
   last word before the comma up to a space is the surname (`Albers`,
   `Albers-Kühn`). Words before it are not put on the file's list. A comma
   after a name in a list (`Mira Albers, Jonas Brandt`) or before a role
   (`Lena Sommer, Geschäftsführerin`) is punctuation: every word is
   learned (review before 0.11.0: read as `Surname, Given`, `Mira` was not
   learned and a later lone `Mira` stayed).
2. **The finding itself is unchanged:** what the detector found is filled
   at its place as before.
3. **A name without such a comma** is learned word by word as before.

## Consequences

- A heading or a role before `Surname, Given` no longer spreads.
- The first part of a double surname without a hyphen (`García Márquez,
  Ana`) is no longer learned; it is found elsewhere only where a detector
  finds it there.

## Enforced by

- `crates/veilq-core/src/names.rs` (`before_surname`, `read`), test
  `a_word_before_surname_and_comma_stays_off_the_list`,
  `a_comma_after_a_name_in_a_list_or_before_a_role_is_no_surname_comma`
