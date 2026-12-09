import { useEffect, useSyncExternalStore } from 'react';
import { create } from 'zustand';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { ChatHost, ChatHostPhone, DaemonEvent } from '@/ipc/types';

type PhonesByHost = Readonly<Record<string, readonly ChatHostPhone[]>>;

const NONE: readonly ChatHostPhone[] = [];

/** The phones with each chat host's terminal open, by host; hosts without any are left out. */
export const usePhonesAtTerminals = create<{ byHost: PhonesByHost }>(() => ({ byHost: {} }));

function phonesOf(host: ChatHost): readonly ChatHostPhone[] {
  return host.state.kind === 'live' ? (host.phoneTerminals ?? NONE) : NONE;
}

function setHost(id: string, phones: readonly ChatHostPhone[]): void {
  usePhonesAtTerminals.setState(({ byHost }) => {
    if (phones.length === 0) {
      if (!(id in byHost)) return { byHost };
      const { [id]: _gone, ...rest } = byHost;
      return { byHost: rest };
    }
    return { byHost: { ...byHost, [id]: phones } };
  });
}

/** Takes in what the background service says about one host. */
export function applyPhoneTerminalEvent(event: DaemonEvent): void {
  if (event.event === 'chatHost.changed') setHost(event.data.id, phonesOf(event.data));
  else if (event.event === 'chatHost.removed') setHost(event.data.id, NONE);
}

/** Every host as `chatHost.list` has them, in place of what was known. */
export function takeHosts(hosts: readonly ChatHost[]): void {
  const byHost: Record<string, readonly ChatHostPhone[]> = {};
  for (const host of hosts) {
    const phones = phonesOf(host);
    if (phones.length > 0) byHost[host.id] = phones;
  }
  usePhonesAtTerminals.setState({ byHost });
}

/**
 * Keeps up with which phones have which terminals open: every host is listed on each
 * connection's snapshot, and `chatHost.changed` and `chatHost.removed` tell the rest. Mounted
 * once, in the main window, so the panes that show it read it at once.
 */
export function useFollowPhoneTerminals(): void {
  const client = useDaemon();
  useEffect(() => {
    let attempt = 0;
    const list = () => {
      const mine = ++attempt;
      client
        .call('chatHost.list', {})
        .then((hosts) => {
          if (mine === attempt) takeHosts(hosts);
        })
        // A background service that can't say keeps what was known; the next snapshot asks again.
        .catch(() => {});
    };
    if (client.connectionState() === 'connected') list();
    const stop = client.subscribe((event) => {
      if (event.event === 'snapshot') list();
      else applyPhoneTerminalEvent(event);
    });
    return () => {
      attempt += 1;
      stop();
    };
  }, [client]);
}

/** The phones looking at this host's terminal now, in the order they opened it. */
export function usePhonesAtTerminal(host: string | null | undefined): readonly ChatHostPhone[] {
  return usePhonesAtTerminals((state) => (host ? (state.byHost[host] ?? NONE) : NONE));
}

/** The host a chat tab's programs run in, as last heard; `null` before it has one. */
export function useTabHost(tabId: string): string | null {
  return useSyncExternalStore(
    (changed) => onHeldHostChange((tab) => tab === tabId && changed()),
    () => chatHostOf(tabId)?.id ?? null,
  );
}
