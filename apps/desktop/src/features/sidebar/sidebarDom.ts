/** The row of `key` in the list, for focus and for laying things over it. */
export function sidebarRow(list: HTMLElement | null, key: string): HTMLElement | null {
  return (
    [...(list?.querySelectorAll<HTMLElement>('[role="row"][data-key]') ?? [])].find(
      (row) => row.dataset.key === key,
    ) ?? null
  );
}
