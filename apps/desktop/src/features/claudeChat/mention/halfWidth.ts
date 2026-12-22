// A Chinese or Japanese input method may type `/` and `@` full width (`／`, `＠`), which neither
// Claude Code nor the lists here read as a command or a mention.

const WHITESPACE = /\s/;

/**
 * The text with the full-width `／` it starts with, or the `＠` a word starts with, in half width.
 * Only in the word the caret is in: what was pasted or written before stays as it is. It is as
 * long as before, so the caret keeps its place.
 */
export function withHalfWidthStart(text: string, caret: number): string {
  let start = caret;
  while (start > 0 && !WHITESPACE.test(text[start - 1] ?? '')) start -= 1;
  if (start === caret) return text;
  const first = text[start];
  const half = first === '＠' ? '@' : first === '／' && start === 0 ? '/' : null;
  return half === null ? text : `${text.slice(0, start)}${half}${text.slice(start + 1)}`;
}
