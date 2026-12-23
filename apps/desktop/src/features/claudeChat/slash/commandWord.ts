// The slash command a message starts with: the name being typed, and what taking or starting one
// makes of the text. Pure text work, as `mention/mentions.ts` is for `@`.
import type { TextAt } from '../mention/useMentionMenu';

/** The first word of a message that starts with a command, its `/` with it. */
const COMMAND = /^\/\S*/;
/** A command's name and no path: `/compact`, not `/Users/me`. */
const NAMED = /^\/[^\s/]*(\s|$)/;

/** Whether a message is a command, not words that open with a path. */
export function isCommand(text: string): boolean {
  return NAMED.test(text);
}

/** What is typed after the `/` that starts the text, the caret in that word; null anywhere else. */
export function commandWordAt(text: string, caret: number | null): string | null {
  const word = COMMAND.exec(text)?.[0];
  if (word === undefined || caret === null || caret < 1 || caret > word.length) return null;
  return word.slice(1);
}

/** The command in place of the word being typed, and the caret after it; other words stay. */
export function withCommand(text: string, name: string): TextAt {
  const rest = text.replace(COMMAND, '');
  // A space already there is the one after the command.
  const space = /^\s/.test(rest) ? '' : ' ';
  return { text: `/${name}${space}${rest}`, caret: name.length + 2 };
}

/**
 * A `/` ahead of what is typed, for a command to be named there. A space keeps it apart: the
 * first word typed is no part of the name.
 */
export function withCommandStart(text: string): TextAt {
  if (NAMED.test(text)) return { text, caret: 1 };
  return { text: text.trim() === '' ? '/' : `/ ${text}`, caret: 1 };
}

/** The words behind a `/` that names no command; null when there is no such `/`, or no words. */
export function withoutCommandStart(text: string): TextAt | null {
  const words = /^\/\s([\s\S]*\S[\s\S]*)$/.exec(text)?.[1];
  return words === undefined ? null : { text: words, caret: words.length };
}
