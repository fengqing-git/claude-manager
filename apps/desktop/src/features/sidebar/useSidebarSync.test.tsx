import { render } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { SidebarTree } from './sidebarTree';
import { useTabOrderSync } from './useSidebarSync';

const NO_TABS: readonly string[] = [];

/** A tree that lists the tabs as one column, in the order given. */
function treeOf(tabs: readonly (TerminalTab | undefined)[]): SidebarTree {
  const roots = tabs.flatMap((tab) =>
    tab
      ? [
          {
            kind: 'shell' as const,
            key: tab.id,
            tab,
            project: '/work',
            projectPath: '/work',
            children: [],
          },
        ]
      : [],
  );
  return {
    pinned: [],
    projects: [{ key: '/work', path: '/work', isLinuxOnly: false, updatedAt: 0, roots }],
    byKey: new Map(),
    parentOf: new Map(),
  };
}

/** Lists the tabs as the store has them, the last two swapped: a rule that flips the order. */
function Flipping() {
  const ids = useTerminalStore((state) => state.order[1] ?? NO_TABS);
  const tabs = useTerminalStore((state) => state.tabs);
  const swapped = [...ids.slice(0, -2), ...ids.slice(-2).reverse()];
  useTabOrderSync(1, treeOf(swapped.map((id) => tabs[id])));
  return null;
}

/** Lists the tabs as the store has them, the first moved to the end: three orders in turn. */
function Rotating() {
  const ids = useTerminalStore((state) => state.order[1] ?? NO_TABS);
  const tabs = useTerminalStore((state) => state.tabs);
  useTabOrderSync(1, treeOf([...ids.slice(1), ...ids.slice(0, 1)].map((id) => tabs[id])));
  return null;
}

/** Lists the tabs in the order it is given, whatever the store has. */
function Given({ ids }: { ids: readonly string[] }) {
  const tabs = useTerminalStore((state) => state.tabs);
  useTabOrderSync(1, treeOf(ids.map((id) => tabs[id])));
  return null;
}

function openTabs(): [string, string, string] {
  const open = () => useTerminalStore.getState().openTab(1, 'shell', '/work');
  return [open(), open(), open()];
}

function countWrites(): { count: () => number; stop: () => void } {
  let writes = 0;
  const stop = useTerminalStore.subscribe((state, previous) => {
    if (state.order[1] !== previous.order[1]) writes += 1;
  });
  return { count: () => writes, stop };
}

const stored = () => useTerminalStore.getState().order[1];

afterEach(() => useTerminalStore.getState().closeAll());

describe('the tabs’ order following the sidebar', () => {
  it('stops rather than write back an order that brings back the one before (A→B→A)', () => {
    const [x, a, b] = openTabs();
    const writes = countWrites();
    expect(() => render(<Flipping />)).not.toThrow();
    writes.stop();
    expect(writes.count()).toBe(2);
    expect(stored()).toEqual([x, a, b]);
  });

  it('stops when the orders it writes go round three or more (A→B→C→A)', () => {
    const [x, a, b] = openTabs();
    const writes = countWrites();
    expect(() => render(<Rotating />)).not.toThrow();
    writes.stop();
    expect(writes.count()).toBe(3);
    expect(stored()).toEqual([x, a, b]);
  });

  it('follows the list back to an earlier order once the tabs stood in its order', () => {
    const [x, a, b] = openTabs();
    const writes = countWrites();
    const view = render(<Given ids={[x, b, a]} />);
    expect(stored()).toEqual([x, b, a]);
    view.rerender(<Given ids={[x, a, b]} />);
    expect(stored()).toEqual([x, a, b]);
    view.rerender(<Given ids={[x, b, a]} />);
    expect(stored()).toEqual([x, b, a]);
    writes.stop();
    expect(writes.count()).toBe(3);
  });
});
