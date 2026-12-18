// What a plugin wrote, made fit to show once more the way the daemon does (cm_model::plain_text):
// plain text without control characters or characters that turn the writing direction, marks
// stacked on one character cut down, and no longer than the daemon lets it be.

/** As cm_proto's MAX_PLUGIN_NAME_CHARS, MAX_PLUGIN_NOTICE_TITLE_CHARS and _BODY_CHARS. */
export const MAX_NAME_CHARS = 40;
export const MAX_TITLE_CHARS = 100;
export const MAX_BODY_CHARS = 1000;
/** Enough for the accents of any script, too few to cover the lines around them. */
const MAX_STACKED_MARKS = 4;

const LINE_BREAK = /\r\n|[\n\r\u0085\u2028\u2029]/u;
/** Control characters but the tab, which counts as a space, and those of writing direction. */
const HIDDEN = /[^\P{Cc}\t]|[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/gu;
const STACKED = new RegExp(`^\\p{M}+|(\\p{M}{${MAX_STACKED_MARKS}})\\p{M}+`, 'gu');

function cleanLines(text: string): string[] {
  return text.split(LINE_BREAK).map((line) =>
    line
      .replace(HIDDEN, '')
      .split(/\s+/u)
      .filter((word) => word !== '')
      .join(' ')
      .replace(STACKED, '$1'),
  );
}

/** `text` cut to `max` characters, the last of them `…` when anything was cut. */
function cut(text: string, max: number): string {
  const characters = Array.from(text);
  if (characters.length <= max) return text;
  const kept = characters
    .slice(0, Math.max(0, max - 1))
    .join('')
    .trimEnd();
  return max > 0 ? `${kept}…` : kept;
}

/** One line: line breaks become spaces, and each run of white space a single space. */
export function plainLine(text: string, max: number): string {
  return cut(
    cleanLines(text)
      .filter((line) => line !== '')
      .join(' '),
    max,
  );
}

/** Quotation marks, and what looks like them. */
const QUOTES =
  /["\u00ab\u00bb\u201c-\u201f\u2033\u2036\u275d\u275e\u300c-\u300f\u301d-\u301f\uff02\uff62\uff63]/gu;

/**
 * One line to stand between quotation marks, as a name within a sentence: without any of its
 * own, which would seem to end them and let the rest pass for words of the app.
 */
export function quotableLine(text: string, max: number): string {
  return plainLine(text.replace(QUOTES, ''), max);
}

/** Lines kept as they are, at most one empty line in a row, none at the start or the end. */
export function plainParagraphs(text: string, max: number): string {
  const lines: string[] = [];
  for (const line of cleanLines(text)) {
    const last = lines.at(-1);
    if (line !== '' || (last !== undefined && last !== '')) lines.push(line);
  }
  if (lines.at(-1) === '') lines.pop();
  return cut(lines.join('\n'), max);
}
