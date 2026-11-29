// `@` mentions in the message box: where one is being typed, and what taking a file makes of it.
// Pure text work; which files there are is `fileList`'s to ask.
import type { FileEntry } from './fileList';

/** Offsets of `@…` in the text: `start` at the `@`, `end` past its last character. */
export interface MentionToken {
  start: number;
  end: number;
  /** What follows the `@`, up to the caret. */
  query: string;
}

const WHITESPACE = /\s/;
/** Format characters (bidirectional overrides among them) would let a path read as another. */
const UNSAFE = /[\s"\p{Cc}\p{Cf}]/u;

/**
 * The mention the caret is in: an `@` at the start of the text or after whitespace, then
 * characters other than whitespace and `@` up to the caret. Null anywhere else.
 */
export function mentionAt(text: string, caret: number): MentionToken | null {
  if (!Number.isInteger(caret) || caret < 0 || caret > text.length) return null;
  let start = caret - 1;
  while (start >= 0) {
    const character = text[start] ?? '';
    if (character === '@') break;
    if (WHITESPACE.test(character)) return null;
    start -= 1;
  }
  if (start < 0) return null;
  if (start > 0 && !WHITESPACE.test(text[start - 1] ?? '')) return null;
  let end = caret;
  while (end < text.length && !WHITESPACE.test(text[end] ?? '') && text[end] !== '@') end += 1;
  return { start, end, query: text.slice(start + 1, caret) };
}

/**
 * Puts a listed entry in place of the token: a file as `@path` and one space, a folder as
 * `@path/` with the caret right after it, so its contents can be listed next.
 */
export function insertMention(
  text: string,
  token: MentionToken,
  entry: FileEntry,
): { text: string; caret: number } {
  const before = text.slice(0, token.start);
  const after = text.slice(token.end);
  if (entry.isDir) {
    const path = entry.path.endsWith('/') ? entry.path : `${entry.path}/`;
    const inserted = `@${path}`;
    return { text: `${before}${inserted}${after}`, caret: before.length + inserted.length };
  }
  // A space already there is the one after the mention: the caret goes past it.
  const mention = `@${entry.path}`;
  const space = WHITESPACE.test(after[0] ?? '') ? '' : ' ';
  return {
    text: `${before}${mention}${space}${after}`,
    caret: before.length + mention.length + 1,
  };
}

/**
 * `@path` for each path at the caret, one space between them and one after the last (the one
 * already there, if any), and a space ahead of them when the caret follows a word.
 */
export function insertAtCaret(
  text: string,
  caret: number,
  mentions: readonly string[],
): { text: string; caret: number } {
  const at = Math.min(Math.max(0, Math.trunc(caret) || 0), text.length);
  if (mentions.length === 0) return { text, caret: at };
  const before = text.slice(0, at);
  const after = text.slice(at);
  const lead = before === '' || WHITESPACE.test(before.at(-1) ?? '') ? '' : ' ';
  const inserted = `${lead}${mentions.map((path) => `@${path}`).join(' ')}`;
  const space = WHITESPACE.test(after[0] ?? '') ? '' : ' ';
  return {
    text: `${before}${inserted}${space}${after}`,
    caret: before.length + inserted.length + 1,
  };
}

/** Whether the text holds a mention the CLI would read: `@` and a character, after a space or at the start. */
export function hasMention(text: string): boolean {
  return /(^|\s)@\S/.test(text);
}

/**
 * A path that can follow `@` as it is. How the CLI quotes one with spaces is not documented, so
 * none is offered.
 */
export function isMentionSafe(path: string): boolean {
  return path !== '' && !UNSAFE.test(path);
}
