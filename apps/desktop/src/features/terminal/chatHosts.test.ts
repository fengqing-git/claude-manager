import { describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { ChatHost, ChatHostQuery } from '@/ipc/types';
import { everyHost } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';

const live = (id: string) => liveHost({ id }, { id });
const ended = (id: string, change: Partial<ChatHost> = {}) =>
  liveHost({ id }, { id, state: { kind: 'ended', endedBy: 'exited' }, ...change });

/** A service with an answer for each `after`; the first one, asked for without, is under ''. */
function service(answers: Record<string, ChatHost[]>) {
  const { client } = fakeClient((_, params) => answers[(params as ChatHostQuery).after ?? '']);
  return { client, asked: () => client.call.mock.calls.map(([, params]) => params) };
}

const ids = (hosts: readonly ChatHost[]) => hosts.map(({ id }) => id);

describe('every host the service holds', () => {
  it('comes as the service gives it when one answer has them all', async () => {
    const all = [ended('a'), live('b'), ended('c')];
    const { client, asked } = service({ '': all });
    expect(await everyHost(client)).toEqual(all);
    expect(await everyHost(client, 'work')).toEqual(all);
    expect(asked()).toStrictEqual([{}, { instance: 'work' }]);
  });

  it('is asked for until none is left, those of older answers first', async () => {
    const { client, asked } = service({
      '': [live('b'), ended('e', { next: 'p1' }), ended('f')],
      p1: [ended('c', { next: 'p2' }), ended('d')],
      p2: [ended('a')],
    });
    expect(ids(await everyHost(client, 'work'))).toEqual(['a', 'c', 'd', 'b', 'e', 'f']);
    expect(asked()).toStrictEqual([
      { instance: 'work' },
      { instance: 'work', after: 'p1' },
      { instance: 'work', after: 'p2' },
    ]);
  });

  it('counts once, as it is now, when it ended between two answers', async () => {
    const { client } = service({
      '': [live('b'), ended('c', { next: 'p1' })],
      p1: [ended('a'), ended('b')],
    });
    const hosts = await everyHost(client);
    expect(ids(hosts)).toEqual(['a', 'b', 'c']);
    expect(hosts[1]?.state.kind).toBe('ended');
  });

  it('is not asked for with `after` where no answer said `next`: an older service refuses it', async () => {
    const all = [ended('a'), live('b')];
    const { client } = fakeClient((_, params) => {
      const isKnown = Object.keys(params as ChatHostQuery).every((field) => field === 'instance');
      if (!isKnown) throw new DaemonError(apiError('invalid_request', 'unknown field'));
      return all;
    });
    expect(await everyHost(client)).toEqual(all);
    expect(await everyHost(client, 'work')).toEqual(all);
  });

  const nonsense: [string, Record<string, ChatHost[]>, string[], number][] = [
    [
      'the same place again',
      { '': [ended('b', { next: 'p1' })], p1: [ended('a', { next: 'p1' })] },
      ['a', 'b'],
      2,
    ],
    [
      'places in a circle',
      {
        '': [ended('c', { next: 'p1' })],
        p1: [ended('b', { next: 'p2' })],
        p2: [ended('a', { next: 'p1' })],
      },
      ['a', 'b', 'c'],
      3,
    ],
    ['a place with nothing there', { '': [ended('a', { next: 'p1' })], p1: [] }, ['a'], 2],
    ['an empty place', { '': [ended('a', { next: '' })] }, ['a'], 1],
    ['null', { '': [ended('a', { next: null as unknown as string })] }, ['a'], 1],
  ];

  it.each(nonsense)('comes to an end when the service says %s', async (_, answers, all, times) => {
    const { client, asked } = service(answers);
    expect(ids(await everyHost(client))).toEqual(all);
    expect(asked()).toHaveLength(times);
  });

  it('is not known when a later answer fails: the first one never passes for all', async () => {
    const lost = new DaemonError(apiError('disconnected', 'lost'));
    const { client } = fakeClient((_, params) => {
      if ((params as ChatHostQuery).after) throw lost;
      return [ended('a', { next: 'p1' })];
    });
    await expect(everyHost(client)).rejects.toBe(lost);
  });
});
