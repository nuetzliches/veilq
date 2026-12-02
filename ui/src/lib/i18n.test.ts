import { describe, expect, it } from 'vitest';
import { de } from '@/lib/messages/de';
import { en } from '@/lib/messages/en';
import { format, systemLocale } from './i18n';
import { describeLocation, missingModels, reviewPlace, reviewText } from './labels';
import schema from '../../../schema/report.schema.json';

describe('systemLocale', () => {
  it('takes German where the first language is German, English otherwise', () => {
    expect(systemLocale(['de-DE', 'en-US'])).toBe('de');
    expect(systemLocale(['de-AT'])).toBe('de');
    expect(systemLocale(['en-GB', 'de-DE'])).toBe('en');
    expect(systemLocale(['fr-FR'])).toBe('en');
    expect(systemLocale([])).toBe('en');
  });
});

describe('format', () => {
  it('fills named placeholders and leaves unknown braces alone', () => {
    expect(format('{n} findings', { n: 3 })).toBe('3 findings');
    expect(format('regex, e.g. KD-\\d{6}')).toBe('regex, e.g. KD-\\d{6}');
  });
});

describe('catalogues', () => {
  const placeholders = (s: string) => [...s.matchAll(/\{([a-z]\w*)\}/g)].map((m) => m[1]).sort();

  it('have the same keys', () => {
    expect(Object.keys(de).sort()).toEqual(Object.keys(en).sort());
  });

  it('use the same placeholders per message', () => {
    for (const [key, message] of Object.entries(en)) {
      expect(placeholders(de[key as keyof typeof en]), key).toEqual(placeholders(message));
    }
  });

  it('write German with umlauts, not their ASCII spelling', () => {
    for (const [key, message] of Object.entries(de)) {
      expect(message, key).not.toMatch(/schwaerz|fuer\b|ueber\b|oeffn|schliess|groess|waehl|loesch|pruef|aender/i);
    }
  });
});

describe('review notes (ADR-0081)', () => {
  const codes: string[] = schema.$defs.ReviewNote.properties.code.enum;

  it('have a message for every code of the report schema, in both languages', () => {
    expect(codes.length).toBeGreaterThan(20);
    for (const code of codes) {
      expect(en, code).toHaveProperty([`review.${code}`]);
      expect(de, code).toHaveProperty([`review.${code}`]);
    }
  });

  it('have no message for a code the schema does not know', () => {
    const keys = Object.keys(en).filter((k) => k.startsWith('review.') && !['review.show', 'review.showTitle', 'review.inPart'].includes(k));
    for (const k of keys) expect(codes, k).toContain(k.slice('review.'.length).replace(/\.one$/, ''));
  });

  it('say a reason with its values, a count of one apart, and fall back to the sentence', () => {
    expect(reviewText('OCR read 2 lines …', { code: 'weak_lines', values: { n: 2, x: 1, y: 2, width: 3, height: 4 } })).toMatch(
      /^Text recognition read 2 lines/,
    );
    expect(reviewText('…', { code: 'weak_lines', values: { n: 1 } })).toMatch(/^Text recognition read 1 line /);
    expect(reviewText('threshold …', { code: 'threshold_raised_for', values: { entity: 'PERSON', from: 70, to: 82.5 } })).toBe(
      'The threshold for Name was raised from 70 % to 82.5 % for this run.',
    );
    expect(reviewText('a sentence of a newer veilq', { code: 'a_new_code' })).toBe('a sentence of a newer veilq');
    expect(reviewText('without a note')).toBe('without a note');
    expect(reviewText('…', { code: 'faces_found', values: { part: 'word/media/image1.png' } })).toMatch(
      /^word\/media\/image1\.png: Faces were found/,
    );
  });

  it('frame a place only where the picture is shown as such', () => {
    expect(reviewPlace({ code: 'weak_lines', values: { n: 1, x: 1, y: 2, width: 3, height: 4, frame: 2 } })).toEqual({
      x: 1,
      y: 2,
      width: 3,
      height: 4,
      frame: 2,
    });
    expect(reviewPlace({ code: 'weak_lines', values: { n: 1, part: 'word/media/image1.png', x: 1, y: 2, width: 3, height: 4 } })).toBeNull();
    expect(reviewPlace({ code: 'faces_found' })).toBeNull();
  });
});

describe('labels', () => {
  it('finds the models a message of veilq asks for', () => {
    expect(missingModels('images need OCR, which is not installed: `veilq models fetch ocr`')).toEqual(['ocr']);
    expect(
      missingModels('PDFs need OCR and PDFium: `veilq models fetch ocr` and `veilq models fetch pdf`\n`veilq models fetch ocr`'),
    ).toEqual(['ocr', 'pdf']);
    expect(missingModels('nothing missing')).toEqual([]);
  });

  it('says where a finding is', () => {
    expect(describeLocation({ kind: 'span', start: 0, end: 4, line: 3, column: 7 })).toBe('line 3, column 7');
    expect(describeLocation({ kind: 'region', part: 'word/media/image1.png', frame: 2, x: 4, y: 8, width: 20, height: 10 })).toBe(
      'word/media/image1.png, page 2',
    );
  });
});
