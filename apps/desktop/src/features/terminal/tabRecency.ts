// When each tab was last in front, to tell which of several was used last and where the screen
// goes back to. Only this window knows: a tab put back after the app comes back counts from when
// it was first opened.
import { type TerminalTab, useTerminalStore } from './terminalStore';

/** By tab, the one left last at the end. */
const leftAt = new Map<string, number>();

useTerminalStore.subscribe((state, previous) => {
  if (state.active !== previous.active) {
    const now = Date.now();
    for (const [slot, id] of Object.entries(previous.active)) {
      if (!id || state.active[Number(slot)] === id) continue;
      leftAt.delete(id);
      leftAt.set(id, now);
    }
  }
  if (state.tabs !== previous.tabs) {
    for (const id of leftAt.keys()) if (!state.tabs[id]) leftAt.delete(id);
  }
});

/** When the tab was opened, from its id (`tab-<time in base 36>-<count>`); 0 for other ids. */
function openedAt(id: string): number {
  const time = /^tab-([0-9a-z]+)-\d+$/.exec(id)?.[1];
  return time ? Number.parseInt(time, 36) : 0;
}

/** The last time the tab was in front: now while it is, else when it was left or opened. */
export function lastUsed(tab: Pick<TerminalTab, 'id' | 'slot'>): number {
  if (useTerminalStore.getState().active[tab.slot] === tab.id) return Date.now();
  return leftAt.get(tab.id) ?? openedAt(tab.id);
}

/** Of these tabs, the one in front now, or last; with none in front yet, the one opened last. */
export function lastInFront<T extends Pick<TerminalTab, 'id' | 'slot'>>(
  tabs: readonly T[],
): T | undefined {
  const { active } = useTerminalStore.getState();
  const left = [...leftAt.keys()].findLast((id) => tabs.some((tab) => tab.id === id));
  return (
    tabs.find((tab) => active[tab.slot] === tab.id) ??
    tabs.find((tab) => tab.id === left) ??
    [...tabs].sort((a, b) => lastUsed(b) - lastUsed(a))[0]
  );
}

/**
 * What comes on screen when `tab`, which is on it, closes with the others in `closing`: the tab
 * looked at last, else, with none looked at yet, the one after it in the list. One in `leaving`
 * is about to close too: it comes only when nothing else is left. Null with nothing left.
 */
export function tabToGoBackTo(
  tab: Pick<TerminalTab, 'id' | 'slot'>,
  closing: ReadonlySet<string>,
  leaving: ReadonlySet<string>,
): string | null {
  const ids = useTerminalStore.getState().order[tab.slot] ?? [];
  const left = ids.filter((id) => !closing.has(id));
  const staying = left.filter((id) => !leaving.has(id));
  const open = staying.length > 0 ? staying : left;
  const looked = [...leftAt.keys()].reverse().find((id) => open.includes(id));
  if (looked) return looked;
  const at = ids.indexOf(tab.id);
  return open.find((id) => ids.indexOf(id) > at) ?? open.at(-1) ?? null;
}
