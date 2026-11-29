// The line that closes a turn: files changed, time, tokens and cost. The CLI reports the numbers
// with the turn's end; which files changed only shows in the calls this view saw.
import type { ChatItem, ChatState, ToolChild } from './chatModel';
import type { ChatUsage } from './protocol';

export interface TurnTokens {
  input: number;
  output: number;
  cacheRead: number;
  cacheWrite: number;
}

export type TurnSummaryItem = Extract<ChatItem, { kind: 'turn_summary' }>;

/** What the plugin adds to a main turn's end; each part only when the CLI gave it. */
export interface TurnNumbers {
  durationMs?: number;
  usage?: TurnTokens;
  costUsd?: number;
}

const EDIT_TOOLS: ReadonlySet<string> = new Set(['Edit', 'Write', 'MultiEdit', 'NotebookEdit']);

function stringField(input: unknown, key: string): string {
  if (typeof input !== 'object' || input === null) return '';
  const value = (input as Record<string, unknown>)[key];
  return typeof value === 'string' ? value : '';
}

/** Distinct files that finished, error-free edits among `calls` wrote to. */
export function changedFiles(calls: readonly ToolChild[]): number {
  const paths = new Set<string>();
  for (const call of calls) {
    if (!EDIT_TOOLS.has(call.tool) || call.state !== 'done') continue;
    const path =
      call.detail?.kind === 'patch'
        ? call.detail.path
        : stringField(call.input, 'file_path') || stringField(call.input, 'notebook_path');
    if (path !== '') paths.add(path);
  }
  return paths.size;
}

/** A session billed by usage: its latest reading has no rate-limit window. */
export function showsCost(usage: ChatUsage | null): boolean {
  return usage !== null && usage.rateLimits.length === 0;
}

/**
 * The calls of the turn that is ending: the main loop's since its prompt or the last summary, and
 * the steps of the subagents its own Agent calls started.
 */
function turnCalls(state: ChatState): ToolChild[] {
  const calls: ToolChild[] = [];
  for (let index = state.items.length - 1; index >= 0; index -= 1) {
    const item = state.items[index];
    if (!item || item.kind === 'user' || item.kind === 'turn_summary') break;
    if (item.kind !== 'tool') continue;
    calls.push(item);
    const agent = state.tasks.find((task) => task.kind === 'agent' && task.id === item.id);
    if (agent) calls.push(...agent.steps);
  }
  return calls;
}

/** The row for a turn that ends now; `state` is the chat as the turn ran, before its end. */
export function summarizeTurn(
  state: ChatState,
  end: TurnNumbers,
  id: string,
  now: number,
): TurnSummaryItem {
  const startedAt = state.turnStartedAt;
  return {
    kind: 'turn_summary',
    id,
    files: changedFiles(turnCalls(state)),
    durationMs: end.durationMs ?? (startedAt === null ? null : Math.max(0, now - startedAt)),
    tokens:
      end.usage ??
      (state.turnTokens > 0
        ? { input: 0, output: state.turnTokens, cacheRead: 0, cacheWrite: 0 }
        : null),
    costUsd: end.costUsd ?? null,
  };
}
