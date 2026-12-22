// The hosts chat tabs moved on from once their `claude` ended, kept until their conversations go
// on. What the background service holds of a conversation (what still waits in it with its
// pictures, how it started, whether anything was said in it) is in the host it last ran in, and
// only `chat.start` takes it from there: a host that ended before that took all of it along.
import type { ChatHost, ChatRef } from '@/ipc/types';
import { endHost, type HostClient, isHostOver, tabOfHost, watchChatHost } from './chatHosts';
import { useTerminalStore } from './terminalStore';

interface Left {
  tabId: string;
  host: ChatHost;
  /** Nothing more comes from it: it may end. */
  release: () => void;
}

/** Oldest first. */
let left: readonly Left[] = [];

function release(isOver: (one: Left) => boolean): void {
  const over = left.filter(isOver);
  if (over.length === 0) return;
  left = left.filter((one) => !over.includes(one));
  for (const one of over) one.release();
}

/**
 * The tab moves on from `host`: settles once the host may end, as the tab's conversation goes on
 * or the tab closes. At once for one whose `claude` still runs: nothing may start beside that.
 */
export function leaveHost(tabId: string, host: ChatHost): Promise<void> {
  if (!isHostOver(host)) return Promise.resolve();
  return new Promise((resolve) => {
    const stop = watchChatHost(host.id, (now) => {
      if (now === null) release((one) => one.host.id === host.id);
    });
    const settle = () => {
      stop();
      resolve();
    };
    left = [...left, { tabId, host, release: settle }];
  });
}

/** Whether a tab left this host and has yet to go on. */
export function isHostLeft(host: string): boolean {
  return left.some((one) => one.host.id === host);
}

/**
 * Ends a host that was left, unless a tab holds it again: the background service may have rebuilt
 * the conversation there by itself, and the tab then joined it.
 */
export async function endLeftHost(client: HostClient, host: string): Promise<void> {
  if (tabOfHost(host) === null) await endHost(client, host);
}

/** The conversation that ran in the newest host the tab left, while that one is still kept. */
export function chatLeftBy(tabId: string): ChatRef | null {
  const ran = left.findLast(
    (one) => one.tabId === tabId && one.host.engine === 'daemon' && one.host.chat !== null,
  );
  return ran?.host.chat ?? null;
}

/** The tab's conversation goes on: the hosts it left may end. */
export function releaseLeftHosts(tabId: string): void {
  release((one) => one.tabId === tabId);
}

/** The conversation goes on in another tab, which now waits for what this one left. */
export function handOnLeftHosts(from: string, to: string): void {
  left = left.map((one) => (one.tabId === from ? { ...one, tabId: to } : one));
}

useTerminalStore.subscribe((state, previous) => {
  if (state.tabs === previous.tabs) return;
  // All of them at once (`closeAll`): the app quits, and its next launch finds what they left, as
  // it finds their own hosts.
  if (Object.keys(state.order).length === 0) left = [];
  else release((one) => !state.tabs[one.tabId]);
});
