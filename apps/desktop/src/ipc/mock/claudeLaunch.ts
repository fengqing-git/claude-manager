// What a starting `claude` was asked on its command line, as far as the mock plays it.

export type MockBaseRef = 'fresh' | 'head';

export interface ClaudeLaunch {
  /** The chat bridge whose plugin this `claude` loads: `env.CM_RENDEZVOUS` of its `--settings`. */
  rendezvous: string | null;
  /** `--worktree`, with the name when one was given. */
  worktree: { name: string | null } | null;
  /** The session `--resume` names. */
  resume: string | null;
  /** The id `--session-id` starts a new conversation under. */
  sessionId: string | null;
  /** `worktree.baseRef` of its `--settings`. */
  baseRef: MockBaseRef | null;
  /** The model `--model` starts the session on. */
  model: string | null;
  /** The effort `--effort` starts the session at. */
  effort: string | null;
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}

function parseSettings(json: string | null): Record<string, unknown> {
  try {
    return record(JSON.parse(json ?? 'null'));
  } catch {
    return {};
  }
}

export function readClaudeLaunch(args: readonly string[]): ClaudeLaunch {
  const indexOf = (...flags: string[]) => args.findIndex((argument) => flags.includes(argument));
  /** What follows a flag; null when the flag is missing, or another flag or nothing follows. */
  const valueAfter = (...flags: string[]): string | null => {
    const at = indexOf(...flags);
    const value = at < 0 ? undefined : args[at + 1];
    return value === undefined || value.startsWith('-') ? null : value;
  };

  const settings = parseSettings(valueAfter('--settings'));
  const rendezvous = record(settings.env).CM_RENDEZVOUS;
  const { baseRef } = record(settings.worktree);
  return {
    rendezvous: typeof rendezvous === 'string' ? rendezvous : null,
    worktree: indexOf('--worktree', '-w') < 0 ? null : { name: valueAfter('--worktree', '-w') },
    resume: valueAfter('--resume', '-r'),
    sessionId: valueAfter('--session-id'),
    baseRef: baseRef === 'fresh' || baseRef === 'head' ? baseRef : null,
    model: valueAfter('--model'),
    effort: valueAfter('--effort'),
  };
}
