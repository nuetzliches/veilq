# ADR-0084: A town's qualifier in parentheses belongs to the address

- **Status:** Accepted (review card, four points, approved by the owner in the conversation, 2026-12-03)
- **Date:** 2026-12-03
- **Deciders:** project owner

## Context

A German town's official name may carry a river, a region or a district
in parentheses: `Halle (Saale)`, `Frankfurt (Oder)`. The seven German
address patterns that read a postcode and a town took the town and up to
two capitalised words after it, but no parenthesis. On a real screenshot of
a client's record the address was filled and its qualifier stayed visible
beside the black box: part of where the person lives.

## Decision

1. **Every German pattern that ends with postcode and town** (`address`,
   `address-postcode`, `address-postcode-lower`,
   `address-postcode-lower-words`, `address-lines`, `address-glued`,
   `address-lines-glued`) takes a qualifier in parentheses right after the
   town: one or two words, each starting with a capital, dots and hyphens
   allowed (`(Westf.)`, `(Kreis Spreetal)`).
2. **A word in parentheses after a town that is no qualifier**
   (`28195 Bremen (Hauptsitz)`) is filled too: a little more than needed,
   never less. A parenthesis that does not follow the town directly stays
   out.

## Consequences

- The address of the reported screenshot is filled whole.
- The table pattern `address-columns` is unchanged: its cells hold no
  qualifier so far.

## Enforced by

- `crates/veilq-core/locales/de/patterns.toml`
- `crates/veilq-core/src/detect/mod.rs`, test
  `a_towns_qualifier_in_parentheses_is_part_of_the_address`
