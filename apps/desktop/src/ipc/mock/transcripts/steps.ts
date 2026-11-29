import type { TeamJobItem } from '../../types';

// biome-ignore lint/suspicious/noControlCharactersInRegex: color codes are what it strips.
const ANSI = /\u001b\[[0-9;]*[A-Za-z]/g;
const MAX_STEP = 120;

/**
 * The task's latest step as the daemon writes it from an item: `Edit src/app.ts`,
 * `Bash pnpm test`, or a plain program's last line; null when the item is no step.
 */
export function stepOf(item: TeamJobItem, worktree: string): string | null {
  if (item.kind === 'output') {
    const lines = item.text.replace(ANSI, '').split('\n');
    const last = lines
      .map((line) => line.trim())
      .filter(Boolean)
      .at(-1);
    return last ? last.slice(0, MAX_STEP) : null;
  }
  if (item.kind !== 'tool') return null;
  const input = (item.input ?? {}) as Record<string, unknown>;
  const word = (key: string) => (typeof input[key] === 'string' ? (input[key] as string) : '');
  const relative = (path: string) =>
    path.startsWith(`${worktree}/`) ? path.slice(worktree.length + 1) : path;
  switch (item.name) {
    case 'TodoWrite':
      return null;
    case 'Read':
    case 'Write':
      return `${item.name} ${relative(word('file_path'))}`;
    case 'Edit': {
      // Codex names the files it changed, not the strings.
      const [first] = Array.isArray(input.changes) ? (input.changes as { path?: string }[]) : [];
      return `Edit ${relative(first?.path ?? word('file_path'))}`;
    }
    case 'Bash':
      return `Bash ${word('command')}`.slice(0, MAX_STEP);
    case 'Grep':
      return `Grep "${word('pattern')}"`;
    case 'Glob':
      return `Glob ${word('pattern')}`;
    case 'WebSearch':
      return `WebSearch ${word('query')}`;
    default:
      return word('command') ? `${item.name} ${word('command')}`.slice(0, MAX_STEP) : item.name;
  }
}
