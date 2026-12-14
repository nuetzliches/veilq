# ADR-0093: A name only NER guessed in one word is not learned

- **Status:** Accepted (review card, six points, approved by the owner in the conversation, 2026-12-14)
- **Date:** 2026-12-14
- **Deciders:** project owner
- **Related:** [ADR-0047](0047-a-name-found-once-is-found-wherever-the-file-names-it.md), [ADR-0086](0086-a-word-before-surname-and-comma-is-not-learned.md)

## Context

The names of a file (ADR-0047) learn the words of every person a detector
finds and fill them wherever the file holds them. NER finds a person in a
word now and then that is none: a capitalised word of the text, a formal
pronoun or a heading. Where NER finds it, that is one false finding. Learned,
the word is filled across the whole file.

On a screenshot of a mail in a downstream legal application NER took a
formal pronoun and a heading's word each for a name once or twice; the
names of the file filled them at 18 places, in every paragraph that held
them.

A list of such words would stop these two and the next one only once it
is on the list, and each word added is a hand-written patch the owner
approves (#161).

## Decision

1. **A person of one word that NER alone proposed is not learned.** It
   stays a finding where it stands; the names of the file do not fill it
   elsewhere.
2. **A cue is another detector's person on its span**: a salutation, a
   name field, a column, any detector but NER and the names of the file,
   whether its candidate won the span or a longer one claimed it.
3. **A name of two or more words from NER is learned as before** (given
   name and surname).
4. **Measured:** seed 1 and the held-out seeds 7001 to 7005, NER and OCR,
   scan and redaction: recall, precision, the misses and the false
   findings as on main; three false findings in pictures move from the
   names of the file to NER, where it found them itself. No corpus profile
   is added: whether NER misreads a word depends on the model and cannot be
   drawn on purpose; a unit test holds the rule.

## Consequences

- The screenshot: the two words filled at 3 places, where NER found them,
  not 18.
- A real surname that stands alone and without a cue once, and that NER
  found there, is found elsewhere in the file only where NER finds it
  again. The corpus loses no value by it.
- NER's own false finding of one word stays; a better model or a decider
  takes it.

## Enforced by

- `crates/veilq-core/src/engine.rs` (`lone_guess`), test
  `one_word_ner_alone_took_for_a_name_is_not_learned`
