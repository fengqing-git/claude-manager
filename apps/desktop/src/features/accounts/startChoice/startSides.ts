// An account is used from one of two sides: 桌面版 (Claude Desktop in its Linux, in windows of
// its own) or 終端機版 (conversations and shells in this app). Both at once share the sandbox's
// memory and CPU, so the app suggests one at a time and never closes either by itself. Only this
// app's tabs count: 協作 tasks and `claudeN` in this computer's terminal are not a side.
import { isLiveTab } from '@/features/sidebar/sidebarTree';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DesktopStatus } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { desktopIsDisabled, desktopIsPreparing } from '../desktop/desktopText';

/** Claude Desktop is on its way or up: the account's 桌面版 side is in use. */
export function desktopInUse(status: DesktopStatus | null): boolean {
  return status?.phase === 'running' || desktopIsPreparing(status);
}

/** Whether a conversation or shell of the account runs in this app, or is on its way. */
export function hasLiveTabs(slot: number): boolean {
  const { order, tabs } = useTerminalStore.getState();
  return (order[slot] ?? []).some((id) => {
    const tab = tabs[id];
    return tab !== undefined && isLiveTab(tab);
  });
}

export type DesktopUnavailable = 'unsupported' | 'preparing' | 'busy';

/**
 * Why the 桌面版 card can't be picked for an account the person may start, as the account's
 * own 桌面版 button would be disabled; null when it can.
 */
export function desktopUnavailable(
  view: InstanceView,
  desktop: { supported: boolean; busy: boolean },
): DesktopUnavailable | null {
  if (!desktopIsDisabled(view, { canStart: true, desktop })) return null;
  if (!desktop.supported) return 'unsupported';
  return desktop.busy ? 'preparing' : 'busy';
}
