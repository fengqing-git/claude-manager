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
/**
 * `"` would close the quotes and `#` cuts a path short; format characters (bidirectional overrides
 * among them) would let one read as another.
 */
const UNSAFE = /["#\p{Cc}\p{Cf}]/u;
/**
 * What the CLI reads whole after a bare `@`: it cuts back to the last ASCII letter, digit or `_`,
 * which a folder's `/` may follow.
 */
const READ_WHOLE = /^\S*\w\/?$/;
/** A quoted folder just taken, the caret after its closing quote. */
const QUOTED_FOLDER = /(^|\s)@"([^"\n]*\/)"$/;

/** `@path`, quoted where the CLI would not read the path whole without. */
export function mentionOf(path: string): string {
  return READ_WHOLE.test(path) ? `@${path}` : `@"${path}"`;
}

/**
 * The mention the caret is in: an `@` at the start of the text or after whitespace, then
 * characters other than whitespace, `@` and `"` up to the caret; or a quoted folder that ends at
 * the caret, so what is in it can be listed. Null anywhere else.
 */
export function mentionAt(text: string, caret: number): MentionToken | null {
  if (!Number.isInteger(caret) || caret < 0 || caret > text.length) return null;
  const folder = text[caret - 1] === '"' ? QUOTED_FOLDER.exec(text.slice(0, caret)) : null;
  if (folder) {
    return { start: folder.index + (folder[1]?.length ?? 0), end: caret, query: folder[2] ?? '' };
  }
  let start = caret - 1;
  while (start >= 0) {
    const character = text[start] ?? '';
    if (character === '@') break;
    // No quoted path is typed here, and after a closing quote the words are plain again.
    if (WHITESPACE.test(character) || character === '"') return null;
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
 * `@path/` with the caret right after it, so its contents can be listed next. A name that is no
 * path, as a team member's, goes as it is.
 */
export function insertMention(
  text: string,
  token: MentionToken,
  entry: FileEntry | { name: string },
): { text: string; caret: number } {
  const before = text.slice(0, token.start);
  const after = text.slice(token.end);
  if ('isDir' in entry && entry.isDir) {
    const inserted = mentionOf(entry.path.endsWith('/') ? entry.path : `${entry.path}/`);
    return { text: `${before}${inserted}${after}`, caret: before.length + inserted.length };
  }
  // A space already there is the one after the mention: the caret goes past it.
  const mention = 'name' in entry ? `@${entry.name}` : mentionOf(entry.path);
  const space = WHITESPACE.test(after[0] ?? '') ? '' : ' ';
  return {
    text: `${before}${mention}${space}${after}`,
    caret: before.length + mention.length + 1,
  };
}

/**
 * A mention of each path at the caret, one space between them and one after the last (the one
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
  const inserted = `${lead}${mentions.map(mentionOf).join(' ')}`;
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

/** Whether a path can be mentioned at all, quoted where need be. */
export function isMentionSafe(path: string): boolean {
  return path !== '' && !UNSAFE.test(path);
}
