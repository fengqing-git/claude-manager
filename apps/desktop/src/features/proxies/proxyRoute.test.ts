import { describe, expect, it } from 'vitest';
import type { InstanceView, ProxyServer } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import {
  accountsThrough,
  behind,
  directlyBehind,
  frontsOf,
  MAX_FRONTS,
  possibleFronts,
  routeText,
} from './proxyRoute';

function proxy(id: string, frontId: string | null = null): ProxyServer {
  return {
    id,
    name: id,
    host: `${id}.example.com`,
    port: 1080,
    hasCredentials: false,
    protocol: 'socks5',
    detail: null,
    frontId,
    createdAt: '2026-12-22T00:00:00Z',
    updatedAt: '2026-12-22T00:00:00Z',
  };
}

function account(name: Parameters<typeof sampleInstance>[0], proxyId: string | null): InstanceView {
  const view = sampleInstance(name);
  return { ...view, instance: { ...view.instance, proxyId } };
}

const names = (proxies: readonly ProxyServer[]) => proxies.map(({ name }) => name);

// exit → tokyo → osaka, and plain on its own.
const exit = proxy('exit', 'tokyo');
const tokyo = proxy('tokyo', 'osaka');
const osaka = proxy('osaka');
const plain = proxy('plain');
const chain = [exit, tokyo, osaka, plain];

const loop = [proxy('a', 'b'), proxy('b', 'c'), proxy('c', 'b'), plain];

/** `count` proxies, each going through the next: p1 → p2 → … */
const row = (count: number) =>
  Array.from({ length: count }, (_, index) =>
    proxy(`p${index + 1}`, index + 1 < count ? `p${index + 2}` : null),
  );

describe('frontsOf', () => {
  it('follows a route from the proxy to this computer', () => {
    expect(names(frontsOf(exit, chain))).toEqual(['tokyo', 'osaka']);
    expect(names(frontsOf(tokyo, chain))).toEqual(['osaka']);
    expect(frontsOf(osaka, chain)).toEqual([]);
  });

  it('works for a proxy that is not saved yet', () => {
    expect(names(frontsOf({ id: '', frontId: 'tokyo' }, chain))).toEqual(['tokyo', 'osaka']);
  });

  it('stops at a loop and at a missing proxy', () => {
    expect(names(frontsOf(proxy('a', 'b'), loop))).toEqual(['b', 'c']);
    expect(frontsOf(proxy('self', 'self'), [proxy('self', 'self')])).toEqual([]);
    expect(names(frontsOf(exit, [exit, tokyo]))).toEqual(['tokyo']);
    expect(frontsOf(exit, [])).toEqual([]);
  });

  it('is written out from this computer to the proxy', () => {
    expect(routeText(frontsOf(exit, chain))).toBe('osaka → tokyo');
    expect(routeText(frontsOf(osaka, chain))).toBe('');
  });
});

describe('behind', () => {
  it('counts the proxy itself and every route through it', () => {
    expect(behind('osaka', chain)).toEqual(new Set(['osaka', 'tokyo', 'exit']));
    expect(behind('tokyo', chain)).toEqual(new Set(['tokyo', 'exit']));
    expect(behind('exit', chain)).toEqual(new Set(['exit']));
    expect(names(directlyBehind('osaka', chain))).toEqual(['tokyo']);
    expect(directlyBehind('exit', chain)).toEqual([]);
  });

  it('ends on a loop', () => {
    expect(behind('b', loop)).toEqual(new Set(['b', 'a', 'c']));
    expect(behind('plain', loop)).toEqual(new Set(['plain']));
  });
});

describe('possibleFronts', () => {
  it('leaves out the proxy and those that would lead back to it', () => {
    expect(names(possibleFronts('osaka', chain))).toEqual(['plain']);
    expect(names(possibleFronts('tokyo', chain))).toEqual(['osaka', 'plain']);
    expect(names(possibleFronts('exit', chain))).toEqual(['tokyo', 'osaka', 'plain']);
    expect(possibleFronts(null, chain)).toEqual(chain);
    expect(possibleFronts(null, [])).toEqual([]);
  });

  it('keeps every route within the limit', () => {
    const full = row(MAX_FRONTS + 1);
    // p1 has the most fronts a proxy may have, so nothing goes through it.
    expect(names(possibleFronts(null, [...full, plain]))).toEqual([
      ...names(full.slice(1)),
      'plain',
    ]);
    // The last one is as far from p1 as allowed: a front of its own would make p1 one too many.
    expect(possibleFronts(`p${MAX_FRONTS + 1}`, [...full, plain])).toEqual([]);
    // One fewer leaves room for a front that has none itself.
    const shorter = [...row(MAX_FRONTS), ...chain];
    expect(names(possibleFronts(`p${MAX_FRONTS}`, shorter))).toEqual(['osaka', 'plain']);
  });

  it('offers a proxy on a loop only what leads out of it', () => {
    expect(names(possibleFronts('b', loop))).toEqual(['plain']);
  });
});

describe('accountsThrough', () => {
  const accounts = [
    account('work', 'exit'),
    account('personal', 'osaka'),
    account('clientA', 'plain'),
    account('research', null),
  ];
  const users = (id: string) =>
    accountsThrough(id, chain, accounts).map(({ instance }) => instance.name);

  it('finds the accounts of the proxy and of every route through it', () => {
    expect(users('osaka')).toEqual(['Work', 'Personal']);
    expect(users('tokyo')).toEqual(['Work']);
    expect(users('plain')).toEqual(['Client A']);
    expect(users('missing')).toEqual([]);
  });
});
