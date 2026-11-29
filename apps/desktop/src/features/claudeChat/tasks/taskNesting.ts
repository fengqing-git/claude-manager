// Tasks a subagent started, shown under it: each list keeps its own order, a child follows the
// task that started it when that task is in the same list, and how deep it sits is told along.
import type { ToolChild } from '../chatModel';
import { isQuietTool } from '../toolSummary';
import type { BackgroundTask } from './taskModel';

/** Past this a row is drawn no further in; it still follows its parent. */
export const MAX_SHOWN_DEPTH = 4;

export interface Nested<T> {
  row: T;
  depth: number;
  /** The task that started it, when that one is in the same list. */
  parent: BackgroundTask | null;
}

/** `rows` with each task's children right after it, in the order they came. */
export function nestTasks<T>(
  rows: readonly T[],
  taskOf: (row: T) => BackgroundTask | null,
): Nested<T>[] {
  const byCli = new Map<string, T>();
  for (const row of rows) {
    const cli = taskOf(row)?.cliId;
    if (cli && !byCli.has(cli)) byCli.set(cli, row);
  }
  const parentOf = (row: T): T | undefined => {
    const parent = taskOf(row)?.parent;
    const found = parent ? byCli.get(parent) : undefined;
    return found === row ? undefined : found;
  };
  const children = new Map<T, T[]>();
  const roots: T[] = [];
  for (const row of rows) {
    const parent = parentOf(row);
    if (parent) children.set(parent, [...(children.get(parent) ?? []), row]);
    else roots.push(row);
  }
  const nested: Nested<T>[] = [];
  const placed = new Set<T>();
  const place = (row: T, depth: number, parent: T | null) => {
    if (placed.has(row)) return;
    placed.add(row);
    nested.push({ row, depth, parent: parent === null ? null : taskOf(parent) });
    for (const child of children.get(row) ?? []) place(child, depth + 1, row);
  };
  for (const row of roots) place(row, 0, null);
  // Rows that only start one another, which no CLI does: each at the top.
  for (const row of rows) place(row, 0, null);
  return nested;
}

/** What a running subagent is doing: its latest call that the panel lists, if any. */
export function latestStep(task: BackgroundTask): ToolChild | null {
  for (let index = task.steps.length - 1; index >= 0; index -= 1) {
    const step = task.steps[index];
    if (step && !isQuietTool(step.tool)) return step;
  }
  return null;
}
