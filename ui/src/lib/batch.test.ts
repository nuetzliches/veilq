import { describe, expect, it } from 'vitest';
import type { Explained, Finding, Redaction } from '@/api';
import { findingValues, releaseMark, sameAs, toggle } from './batch';

// Synthetic: made-up words on a made-up picture of 1000 x 500 pixels.
const region = (x: number, y: number, width: number, height: number, extra: object = {}): Finding => ({
  entity: 'PERSON',
  location: { kind: 'region', x, y, width, height, ...extra },
  confidence: 0.9,
  detector: 'ner',
});

const candidate = (value: string, x: number, y: number, w: number, h: number, extra: Partial<Explained> = {}): Explained => ({
  start: 0,
  end: value.length,
  value,
  entity: 'PERSON',
  detector: 'ner',
  confidence: 0.9,
  threshold: 0.7,
  verdict: 'kept',
  measures: { 'box.x': x / 1000, 'box.y': y / 500, 'box.w': w / 1000, 'box.h': h / 500 },
  ...extra,
});

const picture = (findings: Finding[], candidates: Explained[]): Redaction => ({
  input: '',
  output: '',
  input_spans: [],
  output_spans: [],
  report: { version: 1, findings, review_required: false },
  explain: [{ text: 'line', candidates }],
});

describe('findingValues', () => {
  it('gives a box on a still image the value of the candidate in its middle', () => {
    const findings = [region(100, 100, 80, 20), region(400, 300, 80, 20), region(700, 50, 60, 20)];
    const r = picture(findings, [
      candidate('Tangerin', 104, 102, 70, 16),
      candidate('tangerin ', 404, 302, 70, 16),
      candidate('Velmora', 704, 52, 50, 16),
      // Not kept, and outside every box: no value of a finding.
      candidate('Quirrel', 10, 10, 30, 10, { verdict: 'below_threshold' }),
    ]);
    expect(findingValues(r, findings, { w: 1000, h: 500 })).toEqual(['tangerin', 'tangerin', 'velmora']);
  });

  it('knows no value without the picture size, on a PDF page or in a part', () => {
    const findings = [region(100, 100, 80, 20, { frame: 2 }), region(100, 100, 80, 20, { part: 'word/media/image1.png' })];
    const r = picture(findings, [candidate('Tangerin', 104, 102, 70, 16)]);
    expect(findingValues(r, findings, { w: 1000, h: 500 })).toEqual([null, null]);
    expect(findingValues(r, [region(100, 100, 80, 20)], null)).toEqual([null]);
  });

  it('takes a text finding’s value from its span', () => {
    const r: Redaction = {
      input: 'Herr Tangerin und Frau tangerin',
      output: '',
      input_spans: [
        [5, 13],
        [23, 31],
      ],
      output_spans: [],
      report: { version: 1, findings: [], review_required: false },
    };
    const span = (start: number, end: number): Finding => ({
      entity: 'PERSON',
      location: { kind: 'span', start, end, line: 1, column: start + 1 },
      confidence: 0.9,
      detector: 'ner',
    });
    expect(findingValues(r, [span(5, 13), span(23, 31)], null)).toEqual(['tangerin', 'tangerin']);
  });
});

describe('sameAs', () => {
  it('finds every finding of the same value, and only the one where its value is unknown', () => {
    const values = ['tangerin', null, 'velmora', 'tangerin', null];
    expect(sameAs(values, 0)).toEqual([0, 3]);
    expect(sameAs(values, 1)).toEqual([1]);
  });
});

describe('toggle', () => {
  const releasable = [true, true, false, true, true];

  it('puts a finding aside and takes it back', () => {
    expect(toggle([], 1, releasable, { from: null, shift: false })).toEqual([1]);
    expect(toggle([1, 3], 1, releasable, { from: null, shift: false })).toEqual([3]);
    expect(toggle([], 2, releasable, { from: null, shift: false })).toEqual([]);
  });

  it('puts aside every releasable finding of a range, from the last one clicked', () => {
    expect(toggle([0], 4, releasable, { from: 0, shift: true })).toEqual([0, 1, 3, 4]);
    expect(toggle([], 0, releasable, { from: 3, shift: true })).toEqual([0, 1, 3]);
  });
});

describe('releaseMark', () => {
  it('releases a box with a margin, and text by its value', () => {
    const r = picture([], []);
    expect(releaseMark(r, region(10, 1, 50, 20, { frame: 3 }), 0)).toEqual({
      kind: 'extra_area',
      area: { x: 7, y: 0, width: 56, height: 24, frame: 3 },
      entity: 'PERSON',
    });
    const text: Redaction = { ...r, input: 'Herr Tangerin', input_spans: [[5, 13]] };
    const f: Finding = { entity: 'PERSON', location: { kind: 'span', start: 5, end: 13, line: 1, column: 6 }, confidence: 1, detector: 'ner' };
    expect(releaseMark(text, f, 0)).toEqual({ kind: 'extra', value: 'Tangerin', entity: 'PERSON' });
  });
});
