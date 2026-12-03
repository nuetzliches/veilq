# ADR-0085: A number after its word is a customer number

- **Status:** Accepted (review card, six points, approved by the owner in the conversation, 2026-12-03)
- **Date:** 2026-12-03
- **Deciders:** project owner
- **Related:** #161

## Context

veilq brought no pattern for a customer's, a client's or a contract's
number: a policy of its own had to add one. On a real screenshot of a
client's record, a mail subject `Ihre Nummer für mich` with a seven-digit
number stayed visible. Whose number it is the subject does not say; the
owner asked to fill it when in doubt.

## Decision

1. **A German pattern `customer-number`** finds a value of four digits or
   more, maybe with up to four letters and a hyphen before them and further
   groups after a hyphen or a slash, at confidence 0.75.
2. **Its word is part of the pattern,** as in `file-number-label`: a
   compound ending in `nummer` or `nr` (`Kundennummer`, `Vertragsnummer`,
   `Kd.-Nr.`, `Mandanten-Nr.`), or a possessive before `Nummer`, with `für
   mich` and the like after it (`Ihre Nummer für mich`). `Nummer` alone is
   no such word: a number with a failed checksum after it is a look-alike
   that stays.
3. **The type is `CUSTOMER_NUMBER`**, which the UI and the policy know
   already. It applies to every purpose: a ticket's or an order's number
   after `Ihre Nummer` is filled too, a little more than needed, never
   less.
4. **A number of a kind veilq knows better keeps its kind:** a phone, an
   IBAN or a tax ID is longer or surer.
5. **The corpus holds its case:** `de/text/inbox-1.txt`, the subjects of a
   mail inbox with such numbers beside dates, amounts, a year and a room
   that are none.

The card had the words as context words, listed in `eval/patches.toml` as
a switchable patch. Measured that way, a candidate without its word (0.3)
claimed the span of a longer IBAN read by OCR and of a check-failed number
after `Nummer`, and lost them both or filled a look-alike. With the word in
the pattern, as `file-number-label` has it, there is no boost to switch,
and no entry in `eval/patches.toml`.

## Consequences

- The numbers of the reported screenshot are filled.
- A proposal of a rule from a marked customer number after `Kundennummer`
  gains nothing now: veilq finds it already.

## Enforced by

- `crates/veilq-core/locales/de/patterns.toml` (`customer-number`)
- `crates/veilq-core/src/detect/mod.rs`, test
  `a_number_after_its_word_is_a_customer_number`
- `crates/veilq-core/src/detect/mod.rs`, tests `lookalikes_stay`,
  `a_failed_checksum_read_by_ocr_costs_less`,
  `an_iban_glued_to_its_label_is_an_iban`
- `eval/de/text/inbox-1.txt`
