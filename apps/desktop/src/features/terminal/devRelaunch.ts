import type { QueryClient } from '@tanstack/react-query';
import { holdLastPlace } from '@/app/lastPlace';
import { useSshTerminalStore } from '@/features/sshServers/terminal/sshTerminalStore';
import { resetUpdateWait } from '@/features/updates/updateWaitStore';
import type { DaemonClient } from '@/ipc/client';
import { mockChatHosts } from '@/ipc/mock';
import { saveHeldChats } from './chatHosting';
import { resetChatHosts } from './chatHosts';
import { resetHostRecords } from './hostRecord';
import { resetHostRestore } from './hostRestore';
import { disposeTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

/** What happened to the held chats while the app was closed. */
export type RelaunchKind =
  | 'plain'
  | 'serviceRestarted'
  | 'accountStopped'
  | 'idle'
  | 'otherVersion';

/** Only in development against the mock; tests call these functions themselves. */
export function canSimulateRelaunch(): boolean {
  return import.meta.env.DEV && import.meta.env.MODE !== 'test' && mockChatHosts() !== null;
}

/** Forgets every tab and terminal of the window, as a closed app has none, nor a wait to update. */
function forgetWindow(): void {
  resetUpdateWait();
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  const ssh = useSshTerminalStore.getState();
  for (const tabId of [
    ...Object.keys(useTerminalStore.getState().tabs),
    ...Object.keys(ssh.tabs),
  ]) {
    disposeTerminal(tabId);
  }
  ssh.closeAll();
  useTerminalStore.getState().closeAll();
}

function connected(client: DaemonClient): Promise<void> {
  if (client.connectionState() === 'connected') return Promise.resolve();
  return new Promise((resolve) => {
    const stop = client.onConnectionChange((state) => {
      if (state !== 'connected') return;
      stop();
      resolve();
    });
  });
}

/**
 * Development only: quits the app and opens it again around the mock background service, which
 * goes on. What waited is saved, the window's streams drop the way the shell drops them (held
 * chats go on unwatched, everything else ends), every tab, terminal and cached answer is
 * forgotten, and the app connects again to put its chat tabs back and opens where it was left.
 * `kind` says what happened to the chats meanwhile.
 */
export async function simulateRelaunch(
  kind: RelaunchKind,
  client: DaemonClient,
  queryClient: QueryClient,
): Promise<void> {
  const mock = mockChatHosts();
  if (!mock) return;
  // As quitting does: what the chats have waiting is written to their hosts first, and the place
  // to go back to stays.
  await saveHeldChats();
  holdLastPlace(true);
  const live = mock.hosts.list().filter((host) => host.state.kind === 'live');
  mock.leaveApp();
  forgetWindow();
  if (kind === 'serviceRestarted') mock.hosts.daemonRestarted();
  else if (kind === 'idle') mock.hosts.endAll('idle');
  else if (kind === 'otherVersion') mock.hosts.fromOtherVersion();
  else if (kind === 'accountStopped') {
    await mock.stopAccounts([...new Set(live.map((host) => host.instance))]);
  }
  mock.returnApp();
  await connected(client);
  await queryClient.resetQueries();
  holdLastPlace(false);
  window.location.hash = '#/';
}

/** Development only: another window takes the chats over, or the terminals fall behind. */
export function simulateViewers(kind: 'takenOver' | 'lagged'): void {
  const hosts = mockChatHosts()?.hosts;
  if (kind === 'takenOver') hosts?.takeOver();
  else hosts?.lag();
}

/** Development only: the daemon rebuilds the chats' conversations, or stops after too many. */
export function simulateRecovery(kind: 'rebuilding' | 'stopped'): void {
  const hosts = mockChatHosts()?.hosts;
  if (kind === 'rebuilding') hosts?.rebuild();
  else hosts?.stopRebuilding();
}
