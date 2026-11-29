import { act, screen } from '@testing-library/react';
import { useEffect } from 'react';
import { vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { setUiPreferences } from '@/app/uiPreferences';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { type DesktopAppBridge, type DesktopStatus, provideDesktopApp } from '@/ipc/desktopApp';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceId } from '@/ipc/types';
import { forgetStartMemory } from './startMemory';

/** A quiet mock daemon whose shell's Claude Desktop the test drives itself. */
export function shellWith(options: { isSupported?: boolean } = {}) {
  const listeners = new Set<(status: DesktopStatus) => void>();
  const bridge = {
    isSupported: options.isSupported ?? true,
    open: vi.fn(async (_instance: string) => {}),
    // As the shell answers once the session is over, its closed status already sent.
    close: vi.fn(async (instance: string) => {
      for (const listener of listeners) listener({ instance, phase: 'closed' });
    }),
    statuses: vi.fn(async (): Promise<DesktopStatus[]> => []),
    onStatus: (listener: (status: DesktopStatus) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  } satisfies DesktopAppBridge;
  const connection = createMockConnection({ live: false, latency: 0 });
  provideDesktopApp(connection.host, bridge);
  const call = vi.spyOn(connection.client, 'call');
  const send = (status: DesktopStatus) =>
    act(() => {
      for (const listener of listeners) listener(status);
    });
  const calls = (method: string) => call.mock.calls.filter(([name]) => name === method);
  return { bridge, connection, send, calls };
}

/** Puts back what the start choice remembers, and closes every tab. */
export function resetStartChoice(): void {
  setUiPreferences({ startWith: {}, bothSidesReminderOff: {}, oneSideTipDismissed: false });
  forgetStartMemory();
  useTerminalStore.getState().closeAll();
}

/** A tab of the account that runs, as a conversation the person has open. */
export function liveTab(slot: number): string {
  const store = useTerminalStore.getState();
  const id = store.openTab(slot, 'shell', '/Users/me/Developer/app');
  store.updateTab(id, { phase: 'ready' });
  return id;
}

/** Opens a dialog of the app once, as a button somewhere would. */
export function OpenDialog({ instanceId }: { instanceId: InstanceId }) {
  const dialogs = useDialogs();
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, when shown
  useEffect(() => dialogs.open({ kind: 'startChoice', instanceId }), []);
  return null;
}

export async function findChooser(name: string): Promise<HTMLElement> {
  return screen.findByRole('dialog', { name: `啟動 ${name}` });
}
