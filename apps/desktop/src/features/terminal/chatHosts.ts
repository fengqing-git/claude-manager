import type { DaemonClient } from '@/ipc/client';
import type { ChatHost, DaemonEvent } from '@/ipc/types';

/** The calls a host needs: its record, its end. */
export type HostClient = Pick<DaemonClient, 'call'>;

interface Held {
  host: ChatHost;
  client: HostClient;
}

const byTab = new Map<string, Held>();
/** Hosts that are to end and the background service has not ended yet, as far as it said. */
const closed = new Set<string>();
const watchers = new Map<string, Set<(host: ChatHost | null) => void>>();
const changeListeners = new Set<(tabId: string, host: ChatHost) => void>();

/** The host the background service keeps this chat tab's programs in, as last heard. */
export function chatHostOf(tabId: string): ChatHost | null {
  return byTab.get(tabId)?.host ?? null;
}

export function hostClientOf(tabId: string): HostClient | null {
  return byTab.get(tabId)?.client ?? null;
}

export function tabOfHost(hostId: string): string | null {
  for (const [tabId, held] of byTab) if (held.host.id === hostId) return tabId;
  return null;
}

export function heldTabIds(): string[] {
  return [...byTab.keys()];
}

/** The daemon ran its conversation until its `claude` ended: a new host takes that up. */
function isDaemonDone(host: ChatHost): boolean {
  return host.engine === 'daemon' && host.terminal !== null && !isRoleRunning(host.terminal);
}

/** Whether a tab's programs can go on in this host: it runs, under this version of the app. */
export function isHostUsable(host: ChatHost, appVersion: string): boolean {
  return host.state.kind === 'live' && host.appVersion === appVersion && !isDaemonDone(host);
}

/** Whether nothing more is said in this host: it ended, or only its bridge has yet to. */
export function isHostOver(host: ChatHost): boolean {
  return host.state.kind === 'ended' || isDaemonDone(host);
}

/** Whether no conversation ever ran in this live host, as after a start that failed. */
export function isHostUnused(host: ChatHost): boolean {
  if (host.state.kind !== 'live') return false;
  if (host.engine === 'daemon') return host.chat === null;
  return host.terminal === null && host.bridge === null;
}

export function isRoleRunning(status: ChatHost['terminal']): boolean {
  const kind = status?.state.kind;
  return kind === 'starting' || kind === 'running';
}

export function holdChatHost(tabId: string, host: ChatHost, client: HostClient): void {
  byTab.set(tabId, { host, client });
  for (const listener of changeListeners) listener(tabId, host);
}

/** Lets go of the tab's host without ending it; returns what was held. */
export function releaseChatHost(tabId: string): Held | null {
  const held = byTab.get(tabId) ?? null;
  byTab.delete(tabId);
  return held;
}

/**
 * Ends a host no tab needs any more. One the service cannot be told of now, the connection being
 * gone, ends once it is back (`withoutClosed`).
 */
export async function endHost(client: HostClient, hostId: string): Promise<void> {
  closed.add(hostId);
  try {
    await client.call('chatHost.end', { host: hostId });
    closed.delete(hostId);
  } catch {
    // Still in `closed`.
  }
}

/** Of the hosts the service holds, those that were not to end already; the others end now. */
export function withoutClosed(client: HostClient, hosts: readonly ChatHost[]): ChatHost[] {
  return hosts.filter(({ id }) => {
    // A tab may hold it again: the service went on with its conversation in the same host.
    if (!closed.has(id) || tabOfHost(id) !== null) return true;
    void endHost(client, id);
    return false;
  });
}

/** Where an answer says to go on, having left hosts out. */
const nextOf = (hosts: readonly ChatHost[]) => hosts.find((host) => host.next)?.next;

/**
 * Every host the service holds, or one account's, roughly oldest first. The first answer has all
 * that run, which is enough for who looks for those alone. Once ended ones are too many for it, it
 * leaves the oldest out: they are asked for until none is left, and only of a service that said
 * so, as an older one refuses `after`. When one answer fails the whole does: a host that nobody
 * was given is not gone.
 */
export async function everyHost(client: HostClient, instance?: string): Promise<ChatHost[]> {
  const query = instance === undefined ? {} : { instance };
  let hosts = await client.call('chatHost.list', query);
  const asked = new Set<string>();
  let after = nextOf(hosts);
  while (after && !asked.has(after)) {
    asked.add(after);
    const older = await client.call('chatHost.list', { ...query, after });
    // One that ended meanwhile comes again, as it is now.
    const again = new Set(older.map((host) => host.id));
    hosts = [...older, ...hosts.filter((host) => !again.has(host.id))];
    after = nextOf(older);
  }
  return hosts;
}

/** Hears every newer state of a host a tab holds: its record and revision as well. */
export function onHeldHostChange(listener: (tabId: string, host: ChatHost) => void): () => void {
  changeListeners.add(listener);
  return () => changeListeners.delete(listener);
}

/** Follows one host by its id, held or not, until it is removed (`null`). */
export function watchChatHost(hostId: string, listener: (host: ChatHost | null) => void) {
  const set = watchers.get(hostId) ?? new Set();
  set.add(listener);
  watchers.set(hostId, set);
  return () => {
    set.delete(listener);
    if (set.size === 0) watchers.delete(hostId);
  };
}

/** Takes in what the background service says about hosts. */
export function applyChatHostEvent(event: DaemonEvent): void {
  if (event.event === 'chatHost.changed') {
    const host = event.data;
    const tabId = tabOfHost(host.id);
    const held = tabId === null ? null : byTab.get(tabId);
    if (tabId !== null && held) holdChatHost(tabId, host, held.client);
    for (const listener of [...(watchers.get(host.id) ?? [])]) listener(host);
  } else if (event.event === 'chatHost.removed') {
    const tabId = tabOfHost(event.data.id);
    if (tabId !== null) byTab.delete(tabId);
    for (const listener of [...(watchers.get(event.data.id) ?? [])]) listener(null);
  }
}

/** Forgets every host, as a relaunch of the app would. */
export function resetChatHosts(): void {
  byTab.clear();
  closed.clear();
  watchers.clear();
}
