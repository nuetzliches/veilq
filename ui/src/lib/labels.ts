import type { Area, Location, ReviewNote } from '@/api';
import { catalogs, locale, t, type MessageKey } from '@/lib/i18n';

// Names for what veilq reports in its own words: entity types, actions and
// model components. One without a name of its own is shown as it is.

function known(key: string): key is MessageKey {
  return key in catalogs[locale.value];
}

/** `PERSON` → "Name"; a type of a user's own pattern stays as written. */
export function entityLabel(entity: string): string {
  const key = `entity.${entity}`;
  return known(key) ? t(key) : entity;
}

/** `mask` → "Placeholder". */
export function actionLabel(action: string): string {
  const key = `action.${action}`;
  return known(key) ? t(key) : action;
}

/** `ocr` → "Text in pictures". */
export function modelLabel(name: string): string {
  const key = `model.${name}`;
  return known(key) ? t(key) : name;
}

/** What a model component is for; veilq's own English text where there is no translation. */
export function modelAbout(name: string, about: string): string {
  const key = `model.${name}.about`;
  return known(key) ? t(key) : about;
}

/** `legal` → "Law firm, authority". */
export function purposeLabel(name: string): string {
  const key = `purpose.${name}`;
  return known(key) ? t(key) : name;
}

/** What a purpose is for; veilq's own English text where there is no translation. */
export function purposeAbout(name: string, about: string): string {
  const key = `purpose.${name}.about`;
  return known(key) ? t(key) : about;
}

/**
 * A review reason in the language in use, from its note (ADR-0081): the message of its code, `.one`
 * for a count of 1. A code this UI does not know shows veilq's English sentence, so nothing is hidden.
 */
export function reviewText(sentence: string, note?: ReviewNote): string {
  if (!note) return sentence;
  const v = note.values ?? {};
  const n = typeof v.n === 'number' ? v.n : undefined;
  const key = n === 1 && known(`review.${note.code}.one`) ? `review.${note.code}.one` : `review.${note.code}`;
  if (!known(key)) return sentence;
  const number = (x: unknown) => (typeof x === 'number' ? x.toLocaleString(locale.value) : String(x ?? ''));
  const text = t(key, {
    n: number(n),
    from: number(v.from),
    to: number(v.to),
    rounds: number(v.rounds),
    more: number(n !== undefined ? n - 1 : 0),
    entity: typeof v.entity === 'string' ? entityLabel(v.entity) : '',
    part: typeof v.part === 'string' ? v.part : '',
  });
  // A part's reason taken into its container's report names the part, unless its message does.
  const own = catalogs[locale.value][key];
  return typeof v.part === 'string' && !own.includes('{part}') ? t('review.inPart', { part: v.part, text }) : text;
}

/**
 * The place in the shown picture a review reason names, to frame it: of a still image, or of a PDF's
 * page (`frame`). None for a part of a document or mail, whose picture is not shown as such.
 */
export function reviewPlace(note?: ReviewNote): Area | null {
  const v = note?.values;
  if (!v || v.part !== undefined) return null;
  const { x, y, width, height, frame } = v;
  if (typeof x !== 'number' || typeof y !== 'number' || typeof width !== 'number' || typeof height !== 'number')
    return null;
  const area: Area = { x, y, width, height };
  if (typeof frame === 'number') area.frame = frame;
  return area;
}

/** Where a finding is, in words. */
export function describeLocation(location: Location): string {
  const part = 'part' in location && location.part ? `${location.part}, ` : '';
  switch (location.kind) {
    case 'span':
      return part + t('where.span', { line: location.line, column: location.column });
    case 'cell':
      return (location.sheet ? `${location.sheet}, ` : '') + t('where.cell', { row: location.row, column: location.column });
    case 'region':
      return part + (location.frame ? t('where.page', { page: location.frame }) : t('where.picture'));
  }
}

/**
 * The model components a message of veilq asks for (`veilq models fetch
 * ocr`), so the UI can offer to download them where the message is shown.
 */
export function missingModels(message: string): string[] {
  const names = [...message.matchAll(/veilq models fetch (\w+)/g)].map((m) => m[1]);
  return [...new Set(names)];
}
