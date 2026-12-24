import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { ChatHost, ChatHostQuery, ErrorCode, UpdateChatHost } from '@/ipc/types';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import {
  flushHostRecords,
  hostRecordOf,
  patchHostRecord,
  readHostRecord,
  recordForNewHost,
  resetHostRecords,
} from './hostRecord';

const TAB = { id: 'tab-r', order: 0, title: 'app' };

/**
 * A host the background service keeps; `others` writes as another viewer would, `race` has one
 * write just ahead of each of the next updates, `fail` fails the next ones with `code`, and
 * `leaveOut` has the list give it in a second answer only.
 */
function serve() {
  let server: ChatHost = liveHost(TAB);
  let pending: (() => void) | null = null;
  let isHeld = false;
  let isLeftOut = false;
  let races = 0;
  let failures: { code: ErrorCode; left: number } = { code: 'internal', left: 0 };
  const others = (record: Record<string, unknown>) => {
    server = { ...server, record, revision: server.revision + 10 };
  };
  const { client } = fakeClient(async (method, params) => {
    if (method === 'chatHost.list') {
      const isFirst = !(params as ChatHostQuery).after;
      return isLeftOut && isFirst ? [liveHost({ id: 'newer' }, { next: 'p1' })] : [server];
    }
    if (method !== 'chatHost.update') return null;
    if (isHeld) await new Promise<void>((resolve) => (pending = resolve));
    const update = params as UpdateChatHost;
    if (failures.left > 0) {
      failures.left -= 1;
      throw new DaemonError(apiError(failures.code, 'failed'));
    }
    if (races > 0) {
      races -= 1;
      others({ v: 1, tab: TAB, chat: { draft: `theirs ${races}` } });
    }
    if (server.id !== update.host) throw new DaemonError(apiError('not_found', 'gone'));
    if (update.revision !== server.revision) {
      throw new DaemonError(apiError('conflict', 'changed meanwhile'));
    }
    server = { ...server, record: update.record, revision: server.revision + 1 };
    return server;
  });
  holdChatHost(TAB.id, server, client);
  return {
    client,
    others,
    race: (times: number) => {
      races = times;
    },
    fail: (code: ErrorCode, times: number) => {
      failures = { code, left: times };
    },
    remove: () => {
      server = { ...server, id: 'replaced' };
    },
    leaveOut: () => {
      isLeftOut = true;
    },
    holdWrites: () => {
      isHeld = true;
    },
    letWriteGo: () => {
      isHeld = false;
      pending?.();
    },
  };
}

const updates = (client: ReturnType<typeof serve>['client']) =>
  client.call.mock.calls.filter(([method]) => method === 'chatHost.update').map(([, p]) => p);

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  resetHostRecords();
  resetChatHosts();
  vi.useRealTimers();
});

describe('a held tab’s record', () => {
  it('is written a second after the last change, both parts in one record', async () => {
    const { client } = serve();
    void patchHostRecord(TAB.id, 'tab', { ...TAB, title: 'one' });
    await vi.advanceTimersByTimeAsync(600);
    const written = patchHostRecord(TAB.id, 'chat', { draft: 'hi' });
    await vi.advanceTimersByTimeAsync(999);
    expect(client.call).not.toHaveBeenCalled();
    expect(hostRecordOf(TAB.id)).toEqual({
      v: 1,
      tab: { ...TAB, title: 'one' },
      chat: { draft: 'hi' },
    });
    await vi.advanceTimersByTimeAsync(1);
    expect(await written).toBe(true);
    expect(updates(client)).toEqual([
      {
        host: `host-${TAB.id}`,
        record: { v: 1, tab: { ...TAB, title: 'one' }, chat: { draft: 'hi' } },
        revision: 1,
      },
    ]);
    expect(chatHostOf(TAB.id)?.revision).toBe(2);
  });

  it('is written at once when asked, and once more for what changed while a write was out', async () => {
    const { client, holdWrites, letWriteGo } = serve();
    holdWrites();
    const first = patchHostRecord(TAB.id, 'chat', { sent: 1 }, { immediate: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(updates(client)).toHaveLength(1);
    const second = patchHostRecord(TAB.id, 'chat', { sent: 2 }, { immediate: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(updates(client)).toHaveLength(1);
    letWriteGo();
    expect(await first).toBe(true);
    expect(await second).toBe(true);
    expect(updates(client).map((update) => (update as UpdateChatHost).revision)).toEqual([1, 2]);
    expect(hostRecordOf(TAB.id)?.chat).toEqual({ sent: 2 });
  });

  it('goes on top of the record as it stands now when another viewer wrote meanwhile', async () => {
    const { client, others } = serve();
    others({ v: 1, tab: TAB, chat: { draft: 'theirs' } });
    const written = patchHostRecord(TAB.id, 'tab', { ...TAB, title: 'mine' }, { immediate: true });
    expect(await written).toBe(true);
    expect(client.call.mock.calls.map(([method]) => method)).toEqual([
      'chatHost.update',
      'chatHost.list',
      'chatHost.update',
    ]);
    expect(updates(client)[1]).toEqual({
      host: `host-${TAB.id}`,
      record: { v: 1, tab: { ...TAB, title: 'mine' }, chat: { draft: 'theirs' } },
      revision: 11,
    });
  });

  it('goes on top of a host that only a later answer of the service has', async () => {
    const { client, others, leaveOut } = serve();
    leaveOut();
    others({ v: 1, tab: TAB, chat: { draft: 'theirs' } });
    const written = patchHostRecord(TAB.id, 'tab', { ...TAB, title: 'mine' }, { immediate: true });
    expect(await written).toBe(true);
    expect(updates(client).at(-1)).toEqual({
      host: `host-${TAB.id}`,
      record: { v: 1, tab: { ...TAB, title: 'mine' }, chat: { draft: 'theirs' } },
      revision: 11,
    });
  });

  it('goes on top of another viewer’s write each time it conflicts, a few times at most', async () => {
    const { client, race } = serve();
    race(2);
    const mine = { ...TAB, title: 'mine' };
    expect(await patchHostRecord(TAB.id, 'tab', mine, { immediate: true })).toBe(true);
    expect(client.call.mock.calls.map(([method]) => method)).toEqual([
      'chatHost.update',
      'chatHost.list',
      'chatHost.update',
      'chatHost.list',
      'chatHost.update',
    ]);
    expect(updates(client).at(-1)).toMatchObject({
      record: { v: 1, tab: mine, chat: { draft: 'theirs 0' } },
    });
    client.call.mockClear();
    race(10);
    const busy = patchHostRecord(TAB.id, 'tab', { ...TAB, title: 'again' }, { immediate: true });
    expect(await busy).toBe(false);
    expect(updates(client)).toHaveLength(4);
    expect(hostRecordOf(TAB.id)?.tab.title).toBe('again');
  });

  it('tries a failure it cannot name once more, on the host as it stands now', async () => {
    const { client, fail } = serve();
    fail('internal', 1);
    expect(await patchHostRecord(TAB.id, 'chat', { n: 1 }, { immediate: true })).toBe(true);
    expect(client.call.mock.calls.map(([method]) => method)).toEqual([
      'chatHost.update',
      'chatHost.list',
      'chatHost.update',
    ]);
    client.call.mockClear();
    fail('disconnected', 5);
    expect(await patchHostRecord(TAB.id, 'chat', { n: 2 }, { immediate: true })).toBe(false);
    expect(updates(client)).toHaveLength(2);
    expect(hostRecordOf(TAB.id)?.chat).toEqual({ n: 2 });
  });

  it('is given up when its host is gone, or too large to keep', async () => {
    const { client, remove } = serve();
    const huge = patchHostRecord(TAB.id, 'chat', 'x'.repeat(300 * 1024), { immediate: true });
    expect(await huge).toBe(false);
    expect(client.call).not.toHaveBeenCalled();
    remove();
    const lost = patchHostRecord(TAB.id, 'chat', { small: true }, { immediate: true });
    expect(await lost).toBe(false);
    expect(chatHostOf(TAB.id)).toBeNull();
  });

  it('is saved at once when the app is about to quit', async () => {
    const { client } = serve();
    const written = patchHostRecord(TAB.id, 'chat', { waiting: ['send me'] });
    await flushHostRecords();
    expect(await written).toBe(true);
    expect(updates(client)).toHaveLength(1);
  });

  it('is kept by a tab without a host, for the host it gets', async () => {
    const written = patchHostRecord('tab-new', 'chat', { draft: 'early' }, { immediate: true });
    expect(await written).toBe(false);
    expect(recordForNewHost('tab-new', { id: 'tab-new', order: 0, title: 'app' })).toEqual({
      v: 1,
      tab: { id: 'tab-new', order: 0, title: 'app' },
      chat: { draft: 'early' },
    });
  });
});

describe('whose a taken-up host was', () => {
  const TIDY = { id: 'p1', slug: 'tidy', name: 'Tidy' };

  it('is kept with the plugin that opened it, which a plugin’s origin needs', () => {
    expect(readHostRecord({ v: 1, tab: TAB, origin: 'plugin', plugin: TIDY })).toEqual({
      v: 1,
      tab: TAB,
      origin: 'plugin',
      plugin: TIDY,
    });
    expect(readHostRecord({ v: 1, tab: TAB, origin: 'plugin' })).toEqual({ v: 1, tab: TAB });
    expect(readHostRecord({ v: 1, tab: TAB, origin: 'plugin', plugin: { slug: 'x' } })).toEqual({
      v: 1,
      tab: TAB,
    });
    expect(readHostRecord({ v: 1, tab: TAB, origin: 'phone' })).toEqual({
      v: 1,
      tab: TAB,
      origin: 'phone',
    });
    expect(readHostRecord({ v: 1, tab: TAB })).toEqual({ v: 1, tab: TAB });
  });

  it('is nothing of a host the background service keeps for itself', () => {
    expect(readHostRecord({ madeFor: 'phone' })).toBeNull();
    expect(readHostRecord({ madeFor: 'plugin', plugin: TIDY })).toBeNull();
    expect(
      readHostRecord({ madeFor: 'team', team: 'gab123', goal: 'oab', task: 'tab' }),
    ).toBeNull();
  });

  it('is written with the tab’s record, and never carried to a new host', async () => {
    const { client } = serve();
    void patchHostRecord(TAB.id, 'origin', 'plugin');
    const written = patchHostRecord(TAB.id, 'plugin', TIDY, { immediate: true });
    expect(hostRecordOf(TAB.id)).toMatchObject({ origin: 'plugin', plugin: TIDY });
    expect(await written).toBe(true);
    const [last] = updates(client).slice(-1) as UpdateChatHost[];
    expect(last?.record).toMatchObject({ origin: 'plugin', plugin: TIDY });
    expect(hostRecordOf(TAB.id)).toMatchObject({ origin: 'plugin', plugin: TIDY });
    expect(recordForNewHost(TAB.id, TAB)).toEqual({ v: 1, tab: TAB });
  });
});
