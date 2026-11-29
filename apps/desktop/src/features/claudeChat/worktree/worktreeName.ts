import type { WorktreeLaunch } from './worktreeModel';

// A worktree's name becomes a folder, a branch (`worktree-<name>`) and an argument of `claude`.
// The CLI states its rule only for `EnterWorktree`; this takes one segment of that alphabet.

export type NameProblem = 'invalid' | 'dots';

const MAX_NAME_CHARS = 64;
const NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

/** What is wrong with a name, checked as given: the caller trims. An empty one lets the CLI pick. */
export function nameProblem(name: string): NameProblem | null {
  if (name === '') return null;
  if (name.length > MAX_NAME_CHARS || !NAME.test(name)) return 'invalid';
  // Git refuses these in a branch name.
  if (name.includes('..') || name.endsWith('.') || name.endsWith('.lock')) return 'dots';
  return null;
}

/**
 * The arguments that start `claude` in a worktree. They go last, so a missing name cannot take
 * another argument for one. A name that fails the check never reaches the command line: the CLI
 * picks one instead.
 */
export function worktreeArgs(launch: WorktreeLaunch | undefined): string[] {
  if (!launch) return [];
  const { name } = launch;
  return name !== null && name !== '' && nameProblem(name) === null
    ? ['--worktree', name]
    : ['--worktree'];
}

/** Settings for this launch only: where the new worktree branches from, when the person chose. */
export function worktreeSettings(launch: WorktreeLaunch | undefined): Record<string, unknown> {
  return launch?.setsBase ? { worktree: { baseRef: launch.base } } : {};
}
