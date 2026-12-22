/** Full-width letters on two lines of a card, where the smaller text has room for more. */
const TWO_LINES = 42;

/** Chinese, Japanese and Korean letters and their punctuation take twice the room. */
const WIDE = /[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe4f\uff00-\uff60]/;

/**
 * Whether a text has about two lines on a card. Only such a one is evened out, so that no single
 * word stands alone at its end.
 */
export function isShort(text: string): boolean {
  if (text.length > TWO_LINES * 2 || text.split('\n').length > 2) return false;
  let width = 0;
  for (const letter of text) width += WIDE.test(letter) ? 1 : 0.5;
  return width <= TWO_LINES;
}
