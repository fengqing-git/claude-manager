// What each conversation runs on the side, as rows under it in the sidebar: its subagents and
// background tasks while they run, a subagent's own under it. The tree holds only which tasks
// there are; each row reads what it shows (the latest step, the model) from where the task lives,
// so a step taken redraws one row, never the tree.
import type { BackgroundTask, TaskKind } from '@/features/claudeChat/tasks/taskModel';
import type { DesktopRunningTask } from '@/ipc/types';

/** A conversation shows this many of its running tasks; a row counts the rest. */
export const MAX_CHAT_TASK_ROWS = 6;

/** Enough of a running task to place its row. */
export interface ChatTaskRef {
  id: string;
  cliId: string | null;
  /** The `cliId` of the subagent that started it. */
  parent: string | null;
  title: string;
  /** In milliseconds; null when unknown. */
  startedAt: number | null;
}

/** Where a conversation's running tasks live: its tab's chat, or the daemon's word for it. */
export type ChatTaskSource = { kind: 'tab'; tab: string } | { kind: 'daemon'; session: string };

export const tabTasksKey = (tab: string) => `tab:${tab}`;
export const sessionTasksKey = (session: string) => `session:${session}`;

export function refsOfTasks(tasks: readonly BackgroundTask[] | undefined): ChatTaskRef[] {
  return (tasks ?? [])
    .filter((task) => task.state === 'running' && !task.isCleared)
    .map((task) => ({
      id: task.id,
      cliId: task.cliId,
      parent: task.parent ?? null,
      title: task.title || task.detail,
      startedAt: task.startedAt,
    }));
}

export function refsOfRunning(tasks: readonly DesktopRunningTask[] | undefined): ChatTaskRef[] {
  return (tasks ?? []).map((task) => {
    const started = task.startedAt ? Date.parse(task.startedAt) : Number.NaN;
    return {
      id: task.id,
      cliId: task.cliId ?? null,
      parent: task.parent ?? null,
      title: task.title || task.detail,
      startedAt: Number.isFinite(started) ? started : null,
    };
  });
}

/** One line that changes only when which tasks there are, or how they nest, changes. */
export function refsKey(refs: readonly ChatTaskRef[]): string {
  return refs
    .map((ref) => [ref.id, ref.cliId ?? '', ref.parent ?? '', ref.title, ref.startedAt ?? ''])
    .map((parts) => JSON.stringify(parts))
    .join('\n');
}

export interface PlacedTask {
  ref: ChatTaskRef;
  /** The task it is shown under, by id; null right under the conversation. */
  under: string | null;
}

/**
 * The rows a conversation's running tasks take, parents before their own, oldest first each:
 * at most `max`, and how many more there are.
 */
export function placeTasks(
  refs: readonly ChatTaskRef[],
  max = MAX_CHAT_TASK_ROWS,
): { placed: PlacedTask[]; rest: number } {
  const byCli = new Map<string, ChatTaskRef>();
  for (const ref of refs) if (ref.cliId && !byCli.has(ref.cliId)) byCli.set(ref.cliId, ref);
  const parentOf = (ref: ChatTaskRef) => {
    const found = ref.parent ? byCli.get(ref.parent) : undefined;
    return found && found !== ref ? found : undefined;
  };
  const children = new Map<ChatTaskRef, ChatTaskRef[]>();
  const roots: ChatTaskRef[] = [];
  for (const ref of refs) {
    const parent = parentOf(ref);
    if (parent) children.set(parent, [...(children.get(parent) ?? []), ref]);
    else roots.push(ref);
  }
  const order: PlacedTask[] = [];
  const seen = new Set<ChatTaskRef>();
  const visit = (ref: ChatTaskRef, under: ChatTaskRef | null) => {
    if (seen.has(ref)) return;
    seen.add(ref);
    order.push({ ref, under: under?.id ?? null });
    for (const child of children.get(ref) ?? []) visit(child, ref);
  };
  for (const ref of roots) visit(ref, null);
  // Tasks that only start one another, which no CLI does: each right under the conversation.
  for (const ref of refs) visit(ref, null);
  // With the limit, the list ends with whole rows: a child never shows without its parent.
  const placed = order.slice(0, max);
  return { placed, rest: order.length - placed.length };
}

/** What a task's row names it by and how long it has run, the same wherever it came from. */
export interface ChatTaskView {
  kind: TaskKind;
  title: string;
  detail: string;
  model: string | null;
  effort: string | null;
  startedAt: number | null;
}
