// The rail's folding groups as one flat list, so a task that moves to another group slides
// there: each group's heading, its rows while it is open, an opened shared row's tasks, and the
// way to more of them.
import type { CrewTask } from '@/ipc/types';
import type { RailGroup, SharedRow } from './rail';

/** Rows a group draws at first, and adds each time more are asked for. */
export const GROUP_PAGE = 40;

export type RailEntry =
  | { kind: 'head'; key: string; group: RailGroup; isOpen: boolean }
  | { kind: 'task'; key: string; group: string; task: CrewTask; isNested: boolean }
  /** A shared row: tasks that wait for the same thing, or versions of one spec. */
  | { kind: 'fold'; key: string; group: string; fold: SharedRow; isOpen: boolean }
  | { kind: 'more'; key: string; group: string; left: number };

export interface ListState {
  isOpen: (group: RailGroup) => boolean;
  openFolds: ReadonlySet<string>;
  /** By group key; `GROUP_PAGE` for the others. */
  limits: Readonly<Record<string, number>>;
}

export function entriesOf(groups: readonly RailGroup[], state: ListState): RailEntry[] {
  return groups.flatMap((group): RailEntry[] => {
    const isOpen = state.isOpen(group);
    const head: RailEntry = { kind: 'head', key: `head:${group.key}`, group, isOpen };
    if (!isOpen) return [head];
    const limit = state.limits[group.key] ?? GROUP_PAGE;
    const rows = group.rows.slice(0, limit);
    const left = group.rows.length - rows.length;
    const shown = rows.flatMap((row): RailEntry[] => {
      if (row.kind === 'task') {
        return [{ kind: 'task', key: row.key, group: group.key, task: row.task, isNested: false }];
      }
      const isFoldOpen = state.openFolds.has(row.key);
      const fold: RailEntry = {
        kind: 'fold',
        key: row.key,
        group: group.key,
        fold: row,
        isOpen: isFoldOpen,
      };
      if (!isFoldOpen) return [fold];
      return [
        fold,
        ...row.tasks.map(
          (task): RailEntry => ({
            kind: 'task',
            key: task.id,
            group: group.key,
            task,
            isNested: true,
          }),
        ),
      ];
    });
    const more: RailEntry[] =
      left > 0 ? [{ kind: 'more', key: `more:${group.key}`, group: group.key, left }] : [];
    return [head, ...shown, ...more];
  });
}

/** The tasks on screen, top to bottom, which a Shift press selects between. */
export function orderOf(entries: readonly RailEntry[]): string[] {
  return entries.flatMap((entry) => {
    if (entry.kind === 'task') return [entry.task.id];
    // A shared row that is closed stands for its tasks.
    if (entry.kind === 'fold' && !entry.isOpen) return entry.fold.tasks.map((task) => task.id);
    return [];
  });
}

export interface Place {
  group: string;
  /** The row's place among its group's rows. */
  index: number;
  /** The shared row it is under, if any. */
  fold: string | undefined;
}

/** Where `task` is among the groups. */
export function placeIn(groups: readonly RailGroup[], task: string): Place | null {
  for (const group of groups) {
    for (const [index, row] of group.rows.entries()) {
      if (row.kind === 'task' && row.task.id === task) {
        return { group: group.key, index, fold: undefined };
      }
      if (row.kind !== 'task' && row.tasks.some((each) => each.id === task)) {
        return { group: group.key, index, fold: row.key };
      }
    }
  }
  return null;
}
