import { create } from 'zustand';
import type { TabPhase, TerminalTab } from '@/features/terminal/terminalStore';
import type { ApiError, SshServerId } from '@/ipc/types';

/** A shell on an SSH server, in the window's SSH terminal tabs. */
export interface SshTerminalTab {
  id: string;
  server: SshServerId;
  /** The server's name when the tab opened; kept if the server goes away. */
  name: string;
  /** Counts the tabs of one server in the order they opened: 1, 2, 3… */
  ordinal: number;
  phase: TabPhase;
  exitCode: number | null;
  endedByStop: boolean;
  error: ApiError | null;
}

export type SshTabPatch = Partial<
  Pick<TerminalTab, 'phase' | 'exitCode' | 'endedByStop' | 'error'>
>;

interface SshTerminalState {
  tabs: Record<string, SshTerminalTab>;
  order: string[];
  active: string | null;
  openTab(server: SshServerId, name: string): string;
  closeTab(id: string): void;
  activateTab(id: string): void;
  /** Moves to the tab `offset` places away, wrapping around. */
  cycleTab(offset: number): void;
  updateTab(id: string, patch: SshTabPatch): void;
  closeAll(): void;
}

let nextId = 1;

/**
 * SSH terminal tabs are window state, like account tabs: they survive leaving the page, end
 * when closed, and are never saved.
 */
export const useSshTerminalStore = create<SshTerminalState>()((set, get) => ({
  tabs: {},
  order: [],
  active: null,
  openTab(server, name) {
    const id = `ssh-${Date.now().toString(36)}-${nextId++}`;
    const siblings = Object.values(get().tabs).filter((tab) => tab.server === server);
    const ordinal = Math.max(0, ...siblings.map((tab) => tab.ordinal)) + 1;
    const tab: SshTerminalTab = {
      id,
      server,
      name,
      ordinal,
      phase: 'connecting',
      exitCode: null,
      endedByStop: false,
      error: null,
    };
    set((state) => ({
      tabs: { ...state.tabs, [id]: tab },
      order: [...state.order, id],
      active: id,
    }));
    return id;
  },
  closeTab(id) {
    set((state) => {
      if (!state.tabs[id]) return state;
      const index = state.order.indexOf(id);
      const order = state.order.filter((other) => other !== id);
      const { [id]: _closed, ...tabs } = state.tabs;
      const active =
        state.active === id ? (order[Math.min(index, order.length - 1)] ?? null) : state.active;
      return { tabs, order, active };
    });
  },
  activateTab(id) {
    if (get().tabs[id]) set({ active: id });
  },
  cycleTab(offset) {
    const { order, active } = get();
    if (order.length === 0) return;
    const current = Math.max(0, order.indexOf(active ?? ''));
    const next = order[(current + offset + order.length) % order.length];
    if (next) set({ active: next });
  },
  updateTab(id, patch) {
    set((state) => {
      const tab = state.tabs[id];
      return tab ? { tabs: { ...state.tabs, [id]: { ...tab, ...patch } } } : state;
    });
  },
  closeAll() {
    set({ tabs: {}, order: [], active: null });
  },
}));

/**
 * A tab's title: the server's name, numbered while another tab of the same server is open
 * (「prod-web 1」, 「prod-web 2」).
 */
export function tabTitle(
  tab: SshTerminalTab,
  tabs: readonly SshTerminalTab[],
  name: string,
): string {
  const shared = tabs.some((other) => other.id !== tab.id && other.server === tab.server);
  return shared ? `${name} ${tab.ordinal}` : name;
}
