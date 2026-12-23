/**
 * Claude Code's own commands that are for the words after them: run bare, they say how they are
 * used, or do nothing (2.1.356). Its list of commands does not tell which these are, so of a
 * command of the person's own nothing is known.
 */
const NEED_WORDS: ReadonlySet<string> = new Set([
  'batch',
  'btw',
  'cd',
  'deep-research',
  'goal',
  'subtask',
  'tui',
]);

export function needsWords(name: string): boolean {
  return NEED_WORDS.has(name.toLowerCase());
}
