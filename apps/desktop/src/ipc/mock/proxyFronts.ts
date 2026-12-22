// The proxies another one goes through first: what the daemon refuses, and which part of the
// way it finds not to work.
import { hasOwnFront } from '@/features/proxies/proxyFront';
import { behind, frontsOf, MAX_FRONTS } from '@/features/proxies/proxyRoute';
import type { ProxyId, ProxyServer } from '../types';
import type { MockProxy } from './fixtures';
import { parseMockLink } from './proxyLinks';
import type { MockRuntime } from './runtime';

/** A saved proxy that people can see; the company's own ones are never gone through. */
export function findVisibleProxy(runtime: MockRuntime, id: ProxyId): MockProxy {
  if (runtime.state.hiddenProxies.some((entry) => entry.proxy.id === id)) {
    runtime.fail('proxy_managed', 'the company manages this proxy');
  }
  return runtime.findProxy(id);
}

function refuse(
  runtime: MockRuntime,
  reason: string,
  message: string,
  params: Record<string, string>,
): never {
  return runtime.fail('proxy_front_invalid', message, { reason, ...params });
}

/**
 * Refuses a proxy, as it will be, whose way or that of one that goes through it can't work:
 * one that comes back to itself, is too long, or would need UDP on the way.
 */
export function checkFront(runtime: MockRuntime, { proxy: changed, link }: MockProxy): void {
  if (changed.frontId !== null) findVisibleProxy(runtime, changed.frontId);
  const others = runtime.state.proxies
    .map((entry) => entry.proxy)
    .filter((proxy) => proxy.id !== changed.id);
  const all = [changed, ...others];
  const through = behind(changed.id, all);
  // Its own way comes first, so it is the one named when the others only fail with it.
  for (const proxy of all.filter((candidate) => through.has(candidate.id))) {
    const fronts = frontsOf(proxy, all);
    if ((fronts.at(-1) ?? proxy).frontId !== null) {
      refuse(runtime, 'loop', 'the proxy would go through itself', { proxy: proxy.name });
    }
    if (fronts.length > MAX_FRONTS) {
      refuse(runtime, 'too_many', `a proxy goes through at most ${MAX_FRONTS} others`, {
        proxy: proxy.name,
        limit: String(MAX_FRONTS),
      });
    }
  }
  if (changed.frontId !== null && link && parseMockLink(link).preview.overUdp) {
    refuse(runtime, 'udp', 'a proxy that is reached over UDP can’t go through another one', {
      proxy: changed.name,
    });
  }
}

/** The proxies `proxy` goes through, the nearest first, as the mock keeps them. */
export function frontEntries(
  runtime: MockRuntime,
  proxy: Pick<ProxyServer, 'id' | 'frontId'>,
): MockProxy[] {
  const { proxies } = runtime.state;
  const fronts = frontsOf(
    proxy,
    proxies.map((entry) => entry.proxy),
  );
  return fronts.flatMap(({ id }) => proxies.find((entry) => entry.proxy.id === id) ?? []);
}

/** Whether a proxy gets nowhere on its own, whatever comes before it. */
export function isBroken({ behavior, credentials }: MockProxy): boolean {
  return !behavior.reachable || credentials?.password === 'wrong';
}

/** The way to a proxy must work before anything is said about the proxy itself. */
export function checkWay(runtime: MockRuntime, name: string, fronts: MockProxy[]): void {
  const broken = fronts.toReversed().find(isBroken);
  if (broken) {
    runtime.fail('proxy_front_unreachable', 'a proxy on the way does not work', {
      proxy: name,
      front: broken.proxy.name,
    });
  }
}

/** The proxy itself does not answer. With others before it, which work, the daemon says so. */
export function noAnswer(
  runtime: MockRuntime,
  name: string,
  target: string,
  detail: string | null,
  fronts: MockProxy[],
): never {
  const [nearest] = fronts;
  const isOwn = hasOwnFront(detail);
  if (!nearest && !isOwn) {
    return runtime.fail('proxy_unreachable', `could not connect to ${target}`, { proxy: name });
  }
  // A front node pasted with the proxy stands right before it, and has no name.
  return runtime.fail('proxy_exit_unreachable', 'the way to the proxy works, but not the proxy', {
    proxy: name,
    ...(nearest && !isOwn ? { front: nearest.proxy.name } : {}),
  });
}
