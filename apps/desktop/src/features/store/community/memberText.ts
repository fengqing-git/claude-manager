// Control, zero-width, bidirectional and tag characters; joiners inside emoji stay.
function isInvisible(code: number): boolean {
  return (
    (code < 0x20 && code !== 0x0a) ||
    (code >= 0x7f && code <= 0x9f) ||
    code === 0x200b ||
    code === 0x200e ||
    code === 0x200f ||
    (code >= 0x202a && code <= 0x202e) ||
    (code >= 0x2060 && code <= 0x2064) ||
    (code >= 0x2066 && code <= 0x2069) ||
    code === 0xfeff ||
    (code >= 0xe0000 && code <= 0xe007f)
  );
}

/**
 * Tidies what a member wrote the way the store does before counting and keeping it: no
 * invisible characters, tabs as spaces, no spaces at line ends, at most one blank line in a row.
 */
export function tidyText(text: string): string {
  const visible = [...text.replaceAll('\r\n', '\n').replaceAll('\t', ' ')]
    .filter((character) => !isInvisible(character.codePointAt(0) ?? 0))
    .join('');
  return visible
    .split('\n')
    .map((line) => line.trimEnd())
    .join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** Characters as the store counts them: Unicode code points of the tidied text. */
export function textLength(text: string): number {
  return [...tidyText(text)].length;
}

/** The longest texts the store takes, in characters after tidying. */
export const LIMITS = { comment: 1000, review: 500, report: 1000 } as const;

const COMBINING = /\p{M}/u;

/**
 * Someone else's words for a place that cannot clip them, such as a notification: at most
 * `limit` combining marks on each character, enough for any language and too few to pile up
 * over the lines around it.
 */
export function calmMarks(text: string, limit = 4): string {
  let run = 0;
  let calm = '';
  for (const character of text) {
    run = COMBINING.test(character) ? run + 1 : 0;
    if (run <= limit) calm += character;
  }
  return calm;
}
