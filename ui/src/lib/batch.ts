import type { Area, Finding, Mark, Redaction } from '@/api';
import { byteSlice } from '@/lib/marks';

// Releases in a batch: findings are put aside as "no personal data" one by
// one, and one explicit run applies them all (review card of 2026-12-02,
// ADR-0082). Until then the output shown is the last run's.

/** Room around a released box: OCR reads it a pixel or two off the next time. */
export const RELEASE_MARGIN = 3;

/** The mark that releases finding `i`, or null where none can: a box on a picture, a span in text. */
export function releaseMark(r: Redaction, f: Finding, i: number): Mark | null {
  const l = f.location;
  if (l.kind === 'region') {
    const x = Math.max(0, l.x - RELEASE_MARGIN);
    const y = Math.max(0, l.y - RELEASE_MARGIN);
    const area: Area = {
      x,
      y,
      width: l.width + (l.x - x) + RELEASE_MARGIN,
      height: l.height + (l.y - y) + RELEASE_MARGIN,
    };
    if (l.frame !== undefined) area.frame = l.frame;
    return { kind: 'extra_area', area, entity: f.entity };
  }
  const span = r.input_spans[i];
  return span ? { kind: 'extra', value: byteSlice(r.input, span).trim(), entity: f.entity } : null;
}

/** A value as findings are compared by it: trimmed, in lower case. */
function key(value: string): string {
  return value.trim().toLowerCase();
}

/**
 * Per finding, the value it stands for, where this page can know it: in text from its span; on a
 * still image from the explanation's candidate whose box (`box.*`, shares of the picture) has its
 * middle inside the finding's box. Null where neither says it (a PDF page, an Office file, no
 * explanation): such a finding is put aside alone.
 */
export function findingValues(r: Redaction, findings: Finding[], size: { w: number; h: number } | null): (string | null)[] {
  const boxes =
    size && r.explain
      ? r.explain.flatMap((reading) =>
          reading.candidates.flatMap((c) => {
            const m = c.measures;
            if (!m || m['box.x'] === undefined || m['box.y'] === undefined) return [];
            const cx = (m['box.x'] + (m['box.w'] ?? 0) / 2) * size.w;
            const cy = (m['box.y'] + (m['box.h'] ?? 0) / 2) * size.h;
            return [{ cx, cy, entity: c.entity, value: c.value, kept: c.verdict === 'kept' || !!c.lifted }];
          }),
        )
      : [];
  return findings.map((f, i) => {
    const l = f.location;
    if (l.kind !== 'region') {
      const span = r.input_spans[i];
      return span ? key(byteSlice(r.input, span)) : null;
    }
    if (l.part !== undefined || l.frame !== undefined) return null;
    const inside = boxes.filter(
      (b) => b.entity === f.entity && b.cx >= l.x && b.cx <= l.x + l.width && b.cy >= l.y && b.cy <= l.y + l.height,
    );
    const found = inside.find((b) => b.kept) ?? inside[0];
    return found ? key(found.value) : null;
  });
}

/** The findings that stand for the same value as finding `i`, `i` among them; only `i` where its value is unknown. */
export function sameAs(values: (string | null)[], i: number): number[] {
  const v = values[i];
  if (v === null || v === undefined) return [i];
  return values.flatMap((w, j) => (w === v ? [j] : []));
}

/**
 * The findings put aside after a click on finding `i`: a plain click toggles it, a click with Shift
 * puts aside every releasable finding from the last one clicked to `i`.
 */
export function toggle(
  aside: number[],
  i: number,
  releasable: boolean[],
  range: { from: number | null; shift: boolean },
): number[] {
  if (range.shift && range.from !== null) {
    const [a, b] = range.from < i ? [range.from, i] : [i, range.from];
    const add = [];
    for (let j = a; j <= b; j++) if (releasable[j]) add.push(j);
    return [...new Set([...aside, ...add])].sort((x, y) => x - y);
  }
  if (!releasable[i]) return aside;
  return aside.includes(i) ? aside.filter((j) => j !== i) : [...aside, i].sort((x, y) => x - y);
}
