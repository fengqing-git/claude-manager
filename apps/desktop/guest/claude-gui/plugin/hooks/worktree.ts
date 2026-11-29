// Where the session works, so the view can follow it into a worktree and out: the main session's
// directory, each subagent that works in a directory of its own, and the worktree a finished call
// names.
import type { EngineInterface } from 'claude-code';
import { hasLink, push } from './channel.ts';

const MAX_PATH_CHARS = 4096;
const MAX_BRANCH_CHARS = 256;
const MAX_AGENTS_KEPT = 256;
const CONTROL = /\p{Cc}/u;
/** The tools whose result names the worktree they entered, left, or ran their subagent in. */
const WORKTREE_TOOLS: ReadonlySet<unknown> = new Set([
  'EnterWorktree',
  'ExitWorktree',
  'Agent',
  'Task',
]);

/** The main session's directory as the view last heard it. */
let sentCwd: string | null = null;
/** Subagents whose directory was looked at, oldest first. */
const seenAgents = new Set<string>();

/** A path as the wire takes one: absolute, without a `..` segment or a control character. */
export function pathOf(value: unknown): string | null {
  if (typeof value !== 'string' || !value.startsWith('/') || value.length > MAX_PATH_CHARS) {
    return null;
  }
  return CONTROL.test(value) || value.split('/').includes('..') ? null : value;
}

function branchOf(value: unknown): string | null {
  if (typeof value !== 'string' || value === '' || value.length > MAX_BRANCH_CHARS) return null;
  return CONTROL.test(value) ? null : value;
}

/**
 * Tells the view where the main session works, when that is news. For the main loop's hooks only:
 * in a subagent's, `$.session.cwd()` answers the subagent's directory.
 */
export async function reportCwd($: EngineInterface, cwd?: string) {
  if (!hasLink()) return;
  try {
    const path = pathOf(cwd ?? (await $.session.cwd()));
    if (path === null || path === sentCwd) return;
    sentCwd = path;
    push({ kind: 'cwd', cwd: path });
  } catch {
    // Unread, the view keeps the directory it last heard.
  }
}

/**
 * Looks at where a subagent works, at its first tool call, and tells the view when that is not the
 * main session's directory: a worktree of its own, as a rule. Awaited inside that call's hook,
 * where `$.session.cwd()` answers the subagent's directory.
 */
export async function noteAgentCwd($: EngineInterface, agent: string) {
  if (!hasLink() || seenAgents.has(agent)) return;
  if (seenAgents.size >= MAX_AGENTS_KEPT) {
    const oldest = seenAgents.values().next().value;
    if (oldest !== undefined) seenAgents.delete(oldest);
  }
  seenAgents.add(agent);
  try {
    const path = pathOf(await $.session.cwd());
    if (path !== null && sentCwd !== null && path !== sentCwd) {
      push({ kind: 'agent_worktree', agent, path, branch: null });
    }
  } catch {
    // Unread, the view learns of the worktree when the call that launched the subagent ends.
  }
}

/** The worktree a finished call names: the one it entered or left, or the one its subagent used. */
export function worktreeOf(
  tool: unknown,
  result: unknown,
): { path: string; branch: string | null } | undefined {
  if (!WORKTREE_TOOLS.has(tool) || typeof result !== 'object' || result === null) return undefined;
  const named = result as { worktreePath?: unknown; worktreeBranch?: unknown };
  const path = pathOf(named.worktreePath);
  return path === null ? undefined : { path, branch: branchOf(named.worktreeBranch) };
}
