import type { InstanceView, ProxyServer } from '@/ipc/types';

/** Proxies in front of another, at most; the background service refuses more. */
export const MAX_FRONTS = 4;

/** The proxies `proxy` goes through, the nearest first; stops at a loop or a missing one. */
export function frontsOf(
  proxy: Pick<ProxyServer, 'id' | 'frontId'>,
  all: readonly ProxyServer[],
): ProxyServer[] {
  const fronts: ProxyServer[] = [];
  const seen = new Set([proxy.id]);
  let next = proxy.frontId;
  while (next && !seen.has(next)) {
    const front = all.find((other) => other.id === next);
    if (!front) break;
    seen.add(front.id);
    fronts.push(front);
    next = front.frontId;
  }
  return fronts;
}

/** The way through `fronts` in the order traffic takes it: "Osaka → Tokyo 1". */
export function routeText(fronts: readonly ProxyServer[]): string {
  return fronts
    .map((front) => front.name)
    .reverse()
    .join(' → ');
}

/** The proxies that go through `id` directly: the ones to change before it can be deleted. */
export function directlyBehind(id: string, all: readonly ProxyServer[]): ProxyServer[] {
  return all.filter((proxy) => proxy.frontId === id);
}

/** `id` and every proxy whose route goes through it. */
export function behind(id: string, all: readonly ProxyServer[]): Set<string> {
  const through = all.filter((proxy) => frontsOf(proxy, all).some((front) => front.id === id));
  return new Set([id, ...through.map((proxy) => proxy.id)]);
}

/** The proxies `id` (or a new one, `null`) may go through: no loop, at most MAX_FRONTS ahead. */
export function possibleFronts(id: string | null, all: readonly ProxyServer[]): ProxyServer[] {
  const stepsBefore = (fronts: readonly ProxyServer[]) =>
    fronts.findIndex((front) => front.id === id) + 1;
  // A front also lengthens the routes of the proxies that go through `id` already.
  const longest = Math.max(0, ...all.map((proxy) => stepsBefore(frontsOf(proxy, all))));
  return all.filter((proxy) => {
    const fronts = frontsOf(proxy, all);
    const comesBack = proxy.id === id || stepsBefore(fronts) > 0;
    return !comesBack && longest + 1 + fronts.length <= MAX_FRONTS;
  });
}

/** The accounts that use `id` or a proxy that goes through it. */
export function accountsThrough(
  id: string,
  all: readonly ProxyServer[],
  accounts: readonly InstanceView[],
): InstanceView[] {
  const through = behind(id, all);
  return accounts.filter(
    ({ instance }) => instance.proxyId !== null && through.has(instance.proxyId),
  );
}
