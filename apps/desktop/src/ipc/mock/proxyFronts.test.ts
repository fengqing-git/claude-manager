import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CHAINED_SOCKS5 } from '@/features/proxies/proxyTestKit';
import { toApiError } from '../errors';
import type { MethodName, ParamsOf, ResultOf } from '../methods';
import type { ApiError, ProxyHealth, ProxyId, UpdateProxy } from '../types';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

const HY2 = 'hy2://mock-auth@hy.example.com:443#Hy';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** Asks the mock daemon and lets the simulated delays pass. */
async function call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
  const outcome = connection.client.call(method, params).then(
    (value) => ({ value }),
    (error: unknown) => ({ error }),
  );
  await vi.advanceTimersByTimeAsync(3000);
  const result = await outcome;
  if ('error' in result) throw result.error;
  return result.value;
}

async function failure(asked: Promise<unknown>): Promise<ApiError> {
  try {
    await asked;
  } catch (error) {
    return toApiError(error);
  }
  throw new Error('the call succeeded');
}

const add = (name: string, front?: ProxyId) =>
  call('proxy.create', { name, host: '203.0.113.50', port: 1080, credentials: null, front });

const change = (id: ProxyId, changes: Omit<UpdateProxy, 'id'>) =>
  call('proxy.update', { id, ...changes });

const goThrough = (id: ProxyId, front: ProxyId) => change(id, { front: { set: front } });

const testProxy = (id: ProxyId) => call('proxy.test', { id });

describe('the proxy another one goes through first, in the mock daemon', () => {
  it('is kept until it is changed or cleared', async () => {
    expect((await add('Plain')).frontId).toBeNull();
    const { id, frontId } = await add('Static IP', ids.tokyo);
    expect(frontId).toBe(ids.tokyo);
    expect((await change(id, { patch: { port: 1081 } })).frontId).toBe(ids.tokyo);
    expect((await change(id, { front: 'keep' })).frontId).toBe(ids.tokyo);
    expect((await goThrough(id, ids.seoul)).frontId).toBe(ids.seoul);
    expect((await change(id, { front: 'clear' })).frontId).toBeNull();
  });

  it('can’t lead back to the proxy itself', async () => {
    await goThrough(ids.tokyo, ids.seoul);
    const loop = await failure(goThrough(ids.seoul, ids.tokyo));
    expect(loop.code).toBe('proxy_front_invalid');
    expect(loop.params).toEqual({ reason: 'loop', proxy: 'Seoul Backup' });
    const itself = await failure(goThrough(ids.taipei, ids.taipei));
    expect(itself.params).toEqual({ reason: 'loop', proxy: 'Taipei' });
    // Nothing of a refused change is kept.
    const proxies = await call('proxy.list', null);
    expect(proxies.find((proxy) => proxy.id === ids.seoul)?.frontId).toBeNull();
  });

  it('has at most four before it, counted for every proxy a change reaches', async () => {
    let front: ProxyId = ids.tokyo;
    for (const name of ['One', 'Two', 'Three', 'Four']) front = (await add(name, front)).id;
    const farther = await failure(add('Five', front));
    expect(farther.code).toBe('proxy_front_invalid');
    expect(farther.params).toEqual({ reason: 'too_many', proxy: 'Five', limit: '4' });
    const nearer = await failure(goThrough(ids.tokyo, ids.seoul));
    expect(nearer.params).toEqual({ reason: 'too_many', proxy: 'Four', limit: '4' });
  });

  it('is refused for a proxy that is reached over UDP, which may still be gone through', async () => {
    const saved = await failure(goThrough(ids.osaka, ids.tokyo));
    expect(saved.code).toBe('proxy_front_invalid');
    expect(saved.params).toEqual({ reason: 'udp', proxy: 'Osaka Home' });
    await goThrough(ids.singapore, ids.tokyo);
    const relinked = await failure(change(ids.singapore, { patch: { link: HY2 } }));
    expect(relinked.params).toEqual({ reason: 'udp', proxy: 'Singapore' });
    expect((await goThrough(ids.taipei, ids.osaka)).frontId).toBe(ids.osaka);
  });

  it('is never one of the company’s, or one that is gone', async () => {
    expect((await failure(add('Static IP', ids.companyTokyo))).code).toBe('proxy_managed');
    expect((await failure(add('Static IP', 'gone'))).code).toBe('not_found');
  });

  it('can’t be deleted meanwhile, nor with the last account that uses it', async () => {
    await goThrough(ids.taipei, ids.tokyo);
    await goThrough(ids.seoul, ids.tokyo);
    const inUse = await failure(call('proxy.delete', { id: ids.tokyo }));
    expect(inUse.code).toBe('proxy_in_use');
    expect(inUse.params).toEqual({ proxy: 'Tokyo 1', proxies: 'Taipei, Seoul Backup' });

    await call('instance.update', { id: ids.research, patch: { proxyId: ids.tokyo } });
    await call('instance.delete', { id: ids.research, confirm: 'claude4', deleteProxy: true });
    const left = await call('proxy.list', null);
    expect(left.map((proxy) => proxy.id)).toContain(ids.tokyo);
  });
});

describe('tests through other proxies, in the mock daemon', () => {
  it('say which part of the way does not work, the first from this computer on', async () => {
    await goThrough(ids.taipei, ids.tokyo);
    expect((await testProxy(ids.taipei)).country).toBe('TW');
    await goThrough(ids.tokyo, ids.seoul);
    const onTheWay = await failure(testProxy(ids.taipei));
    expect(onTheWay.code).toBe('proxy_front_unreachable');
    expect(onTheWay.params).toEqual({ proxy: 'Taipei', front: 'Seoul Backup' });

    await change(ids.tokyo, { front: 'clear' });
    await goThrough(ids.seoul, ids.tokyo);
    const exit = await failure(testProxy(ids.seoul));
    expect(exit.code).toBe('proxy_exit_unreachable');
    expect(exit.params).toEqual({ proxy: 'Seoul Backup', front: 'Tokyo 1' });
    // With nothing before it, the error is the one it always was.
    await change(ids.seoul, { front: 'clear' });
    expect((await failure(testProxy(ids.seoul))).code).toBe('proxy_unreachable');
  });

  it('try a saved proxy another way with what is stored for it, saving nothing', async () => {
    const stored = { saved: ids.taipei, host: '', port: 0, credentials: null, link: null };
    const through = (front: ProxyId | null) => call('proxy.testDraft', { ...stored, front });
    expect((await through(ids.tokyo)).country).toBe('TW');
    const down = await failure(through(ids.seoul));
    expect(down.params).toEqual({ proxy: 'Taipei', front: 'Seoul Backup' });
    expect((await failure(through(ids.taipei))).code).toBe('proxy_front_invalid');

    await goThrough(ids.taipei, ids.seoul);
    expect((await through(null)).country).toBe('TW');
    expect((await failure(testProxy(ids.taipei))).code).toBe('proxy_front_unreachable');

    const mixed = { ...stored, host: 'tpe.example.org', port: 1080 };
    expect((await failure(call('proxy.testDraft', mixed))).code).toBe('invalid_request');
  });

  it('try settings that are not saved through a proxy that is', async () => {
    const typed = { host: 'offline.example.com', port: 1080, credentials: null };
    const silent = await failure(call('proxy.testDraft', { ...typed, front: ids.tokyo }));
    expect(silent.code).toBe('proxy_exit_unreachable');
    expect(silent.params).toEqual({ proxy: 'offline.example.com:1080', front: 'Tokyo 1' });
    // A front node of its own has no name to give.
    const link = CHAINED_SOCKS5.replace('203.0.113.50', 'offline.example.com');
    const own = await failure(
      call('proxy.testDraft', { host: '', port: 0, credentials: null, link }),
    );
    expect(own.code).toBe('proxy_exit_unreachable');
    expect(own.params).toEqual({ proxy: 'offline.example.com:1080' });
  });

  it('tell the accounts whose proxy goes through one that changed how they do', async () => {
    const personal: ProxyHealth[] = [];
    connection.client.subscribe((event) => {
      if (event.event !== 'proxy.health' || event.data.instance !== ids.personal) return;
      personal.push(event.data.health);
    });
    await call('instance.update', { id: ids.personal, patch: { proxyId: ids.taipei } });
    await goThrough(ids.taipei, ids.seoul);
    expect(personal.at(-1)).toBe('down');
    await change(ids.seoul, { patch: { host: 'kr.example.com' } });
    expect(personal.at(-1)).toBe('healthy');
  });
});
