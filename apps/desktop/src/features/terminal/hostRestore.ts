import type { DaemonClient } from '@/ipc/client';
import type { ChatHost, InstanceView } from '@/ipc/types';
import { AttachQueue } from './attachQueue';
import { chatHostOf, holdChatHost, releaseChatHost, withoutClosed } from './chatHosts';
import { endLeftHost, isHostLeft, leaveHost } from './leftHosts';
import { heldEndOf, planRestore } from './restorePlan';
import type { SessionTarget } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

/** Replays that run at once; the rest wait their turn, the tabs on screen first. */
const MAX_ATTACHING = 4;

const listeners = new Set<(tabId: string, host: ChatHost) => void>();
const queue = new AttachQueue(MAX_ATTACHING);
let restoring: Promise<void> | null = null;
let isAskedAgain = false;

/**
 * Hears each chat tab put back into this window from the host the background service kept it in:
 * after the app came back (once the tab is in the store, before or while its terminal attaches,
 * and for a host that ended too), and when the person takes a tab back from another window.
 */
export function onHostRestored(listener: (tabId: string, host: ChatHost) => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function notifyHostRestored(tabId: string, host: ChatHost): void {
  for (const listener of [...listeners]) {
    try {
      listener(tabId, host);
    } catch (error) {
      console.error('A listener for a restored chat tab failed.', error);
    }
  }
}

export interface RestoreTarget {
  client: DaemonClient;
  appVersion: string;
  instances: readonly InstanceView[];
  /** What a tab of this account attaches with. */
  targetFor: (instance: string) => SessionTarget;
}

function attach(tabId: string, host: ChatHost, target: RestoreTarget, isUrgent: boolean): void {
  if (host.engine === 'daemon') {
    attachDaemonTab(tabId, host, target, isUrgent);
    return;
  }
  // The registry brings xterm.js in, which the start of the app does without.
  queue.add(
    tabId,
    () =>
      import('./terminalRegistry').then((registry) =>
        registry.reattachTerminal(tabId, target.targetFor(host.instance), host.id),
      ),
    isUrgent,
  );
}

/** A tab on the daemon's engine watches its conversation again, and its terminal once it runs. */
function attachDaemonTab(tabId: string, host: ChatHost, target: RestoreTarget, isUrgent: boolean) {
  const session = target.targetFor(host.instance);
  queue.add(
    tabId,
    async () => {
      const { watchDaemonHost } = await import('@/features/claudeChat/viewer/daemonStart');
      await watchDaemonHost(tabId, target.client, host);
      const { attachWhenStarted } = await import('./daemonTerminal');
      await attachWhenStarted(tabId, session, host.id);
    },
    isUrgent,
  );
}

/** A tab the window still has: its stream may have gone with the connection. */
function rejoin(tabId: string, host: ChatHost, target: RestoreTarget): void {
  const held = chatHostOf(tabId);
  if (held && held.id !== host.id) return;
  holdChatHost(tabId, host, target.client);
  const state = useTerminalStore.getState();
  const tab = state.tabs[tabId];
  if (tab?.phase !== 'failed' || tab.error?.code !== 'disconnected') return;
  const end = heldEndOf(host, target.appVersion);
  if (end === null) attach(tabId, host, target, state.active[tab.slot] === tabId);
  else
    state.updateTab(tabId, { phase: 'exited', error: null, held: { kind: 'ended', reason: end } });
  // The connection took the bridge's stream along too: the chat view watches it again, or hears
  // why it ended.
  notifyHostRestored(tabId, host);
}

async function restore(target: RestoreTarget): Promise<void> {
  let hosts: ChatHost[];
  try {
    hosts = withoutClosed(target.client, await target.client.call('chatHost.list', {}));
  } catch {
    // An older background service holds no chats.
    return;
  }
  const slots = new Map(target.instances.map((view) => [view.instance.id, view.instance.slot]));
  const plan = planRestore(hosts, {
    appVersion: target.appVersion,
    slotOf: (instance) => slots.get(instance) ?? null,
    tabs: useTerminalStore.getState().tabs,
  });
  for (const host of plan.closing) void endLeftHost(target.client, host.id);
  for (const { tabId, host } of plan.restored) holdChatHost(tabId, host, target.client);
  const store = useTerminalStore.getState();
  for (const { slot, tabs, active, collapsed } of plan.slots) {
    store.restoreTabs(slot, tabs, { active, collapsed });
  }
  for (const { tabId, host } of plan.left) {
    if (isHostLeft(host.id)) continue;
    // Its live one was made, but the window never heard: the tab takes that over (`rejoin`).
    if (chatHostOf(tabId)?.id === host.id) releaseChatHost(tabId);
    void leaveHost(tabId, host).then(() => endLeftHost(target.client, host.id));
  }
  for (const { tabId, host } of plan.restored) notifyHostRestored(tabId, host);
  for (const { tabId, host } of plan.kept) rejoin(tabId, host, target);
  for (const { tabId, host, isActive } of plan.attach) attach(tabId, host, target, isActive);
}

/**
 * Puts back the chat tabs the background service holds, once connected: each in its place,
 * live ones attaching again (at most four at once, the tabs on screen first), ended ones saying
 * why. Tabs the window has already are left as they are, unless the connection took their
 * stream along.
 */
export function restoreHeldTabs(target: RestoreTarget): Promise<void> {
  if (restoring) {
    isAskedAgain = true;
    return restoring;
  }
  restoring = restore(target).finally(() => {
    restoring = null;
    if (isAskedAgain) {
      isAskedAgain = false;
      void restoreHeldTabs(target);
    }
  });
  return restoring;
}

/** The tab came on screen: if it waits to attach, it goes next. */
export function promoteAttach(tabId: string): void {
  queue.promote(tabId);
}

/** Forgets what waits to attach, as a relaunch of the app would. */
export function resetHostRestore(): void {
  queue.clear();
  isAskedAgain = false;
}
