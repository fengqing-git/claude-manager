// When each tab was last in front, to tell which of several was used last. Only this window
// knows: a tab put back after the app comes back counts from when it was first opened.
import { type TerminalTab, useTerminalStore } from './terminalStore';

const leftAt = new Map<string, number>();

useTerminalStore.subscribe((state, previous) => {
  if (state.active !== previous.active) {
    const now = Date.now();
    for (const [slot, id] of Object.entries(previous.active)) {
      if (id && state.active[Number(slot)] !== id) leftAt.set(id, now);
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
