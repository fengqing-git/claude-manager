/** A row of the list: a folder, a conversation, a shell, a task, or the one that shows more. */
export const SIDEBAR_ROW = '[role="row"][data-key]';

/** The rows shown, from the top. */
export function sidebarRows(list: HTMLElement | null): HTMLElement[] {
  return [...(list?.querySelectorAll<HTMLElement>(SIDEBAR_ROW) ?? [])];
}

/** The row of `key` in the list, for focus and for laying things over it. */
export function sidebarRow(list: HTMLElement | null, key: string): HTMLElement | null {
  return sidebarRows(list).find((row) => row.dataset.key === key) ?? null;
}

/** Whether any of the row shows in what it scrolls in. */
export function isRowInSight(row: HTMLElement, scroller: HTMLElement): boolean {
  const { top, bottom } = row.getBoundingClientRect();
  const view = scroller.getBoundingClientRect();
  return bottom > view.top && top < view.bottom;
}

/** The row as far from `row` as the list shows at once, down or up; the last one before the end. */
export function rowPageAway(
  row: HTMLElement,
  scroller: HTMLElement,
  direction: 'down' | 'up',
): HTMLElement {
  const rows = sidebarRows(scroller);
  if (direction === 'up') rows.reverse();
  const { top, height } = row.getBoundingClientRect();
  const page = scroller.clientHeight - height;
  const beyond = rows.slice(rows.indexOf(row) + 1);
  const within = beyond.filter((next) => Math.abs(next.getBoundingClientRect().top - top) <= page);
  return within.at(-1) ?? beyond[0] ?? row;
}
