// Which tasks the person selected in the rail, as pure steps: one press, a Shift press over a
// range, a whole group at once.

export interface Selection {
  ids: ReadonlySet<string>;
  /** Where a Shift press starts from: the task pressed last without it. */
  anchor: string | null;
}

export const NOTHING_SELECTED: Selection = { ids: new Set(), anchor: null };

/** Selects one task or lets it go. */
export function toggled(selection: Selection, task: string): Selection {
  const ids = new Set(selection.ids);
  if (!ids.delete(task)) ids.add(task);
  return { ids, anchor: task };
}

/**
 * Shift: everything from `start` (the last press) to `task`, as the rows stand in `order`,
 * joins the selection. With nothing to start from it is one press.
 */
export function extended(
  selection: Selection,
  task: string,
  order: readonly string[],
  start: string | null = selection.anchor,
): Selection {
  const to = order.indexOf(task);
  const from = start === null ? -1 : order.indexOf(start);
  if (to < 0 || from < 0) return toggled(selection, task);
  const ids = new Set(selection.ids);
  for (const each of order.slice(Math.min(from, to), Math.max(from, to) + 1)) ids.add(each);
  return { ids, anchor: start };
}

/** Selects all of `tasks`, or lets all of them go. */
export function withMany(
  selection: Selection,
  tasks: readonly string[],
  isSelected: boolean,
): Selection {
  const ids = new Set(selection.ids);
  for (const task of tasks) {
    if (isSelected) ids.add(task);
    else ids.delete(task);
  }
  return { ids, anchor: selection.anchor };
}

export type SelectionMark = 'none' | 'some' | 'all';

/** How much of `tasks` is selected, for the box beside a group. */
export function markOf(tasks: readonly string[], ids: ReadonlySet<string>): SelectionMark {
  const count = tasks.filter((task) => ids.has(task)).length;
  if (count === 0) return 'none';
  return count === tasks.length ? 'all' : 'some';
}
