import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { type FolderNotes, notesAfter } from '@/features/workspace/currentFolder';
import { apiError, DaemonError } from '@/ipc/errors';
import type { ChatHost, ChatHostQuery, ErrorCode } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost, type Stream, targetOf } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { onHostRestored, resetHostRestore, restoreHeldTabs } from './hostRestore';
import { chatLeftBy, releaseLeftHosts } from './leftHosts';
import { closeTab } from './tabActions';
import { disposeTerminal } from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('@xterm/xterm', async () => ({ Terminal: (await import('./heldTestKit')).FakeTerminal }));
vi.mock('@xterm/addon-fit', async () => ({ FitAddon: (await import('./heldTestKit')).FakeFit }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

const view = sampleInstance('work');
const { slot } = view.instance;
let streams: Stream[] = [];

const host = (tab: Record<string, unknown> & { id: string }, change: Partial<ChatHost> = {}) =>
  liveHost(tab, { instance: view.instance.id, ...change });

/** From a service with `hosts`; one of them says `next` when it gives `older` for that. */
async function restore(hosts: ChatHost[] | Error, older: ChatHost[] = []) {
  const fake = fakeClient((method, params) => {
    if (method !== 'chatHost.list') return null;
    if (hosts instanceof Error) throw hosts;
    return (params as ChatHostQuery).after ? older : hosts;
  });
  streams = fake.streams;
  await restoreHeldTabs({
    client: fake.client,
    appVersion: '1.0.0',
    instances: [view],
    targetFor: (instance) => targetOf(fake.client, instance),
  });
  return fake;
}

/** A service that holds `hosts` and can go out of reach. */
function service(hosts: ChatHost[]) {
  const link = { isUp: true };
  const { client, streams: opened } = fakeClient((method) => {
    if (!link.isUp) throw new Error('disconnected');
    return method === 'chatHost.list' ? hosts : null;
  });
  streams = opened;
  const connect = () => {
    link.isUp = true;
    client.call.mockClear();
    return restoreHeldTabs({
      client,
      appVersion: '1.0.0',
      instances: [view],
      targetFor: (instance) => targetOf(client, instance),
    });
  };
  return { client, link, connect };
}

type Calls = Pick<ReturnType<typeof fakeClient>, 'client'>;
const ends = ({ client }: Calls) =>
  client.call.mock.calls.filter(([method]) => method === 'chatHost.end');
const attaches = () => streams.filter((stream) => stream.kind === 'attach');
const state = () => useTerminalStore.getState();

afterEach(async () => {
  // Attaches still out end, those only on their way too, so the next test has the queue to itself.
  await vi.dynamicImportSettled();
  for (const stream of attaches()) {
    stream.handlers.onEvent({ error: { code: 'internal', message: 'test over' } });
  }
  for (const id of Object.keys(state().tabs)) disposeTerminal(id);
  state().closeAll();
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  streams = [];
});

describe('putting held chat tabs back', () => {
  it('puts each tab in its place, then tells the chat side with the tab already there', async () => {
    const heard: [string, string, boolean][] = [];
    const stop = onHostRestored((tabId, restored) =>
      heard.push([tabId, restored.id, state().tabs[tabId] !== undefined]),
    );
    await restore([
      host({ id: 'second', order: 1 }),
      host({ id: 'first', order: 0, isActive: true }),
      host({ id: 'sub', order: 2, parent: 'first' }),
      host({ id: 'ended', order: 3 }, { state: { kind: 'ended', endedBy: 'daemon_restarted' } }),
    ]);
    stop();
    expect(state().order[slot]).toEqual(['first', 'sub', 'second', 'ended']);
    expect(state().active[slot]).toBe('first');
    expect(state().tabs.sub?.parent).toBe('first');
    expect(heard).toEqual([
      ['first', 'host-first', true],
      ['sub', 'host-sub', true],
      ['second', 'host-second', true],
      ['ended', 'host-ended', true],
    ]);
    expect(chatHostOf('second')?.id).toBe('host-second');
    await vi.waitFor(() => expect(attaches()).toHaveLength(3));
    expect(attaches()[0]?.params).toEqual({ host: 'host-first', role: 'terminal' });
    expect(state().tabs.ended).toMatchObject({
      phase: 'exited',
      held: { kind: 'ended', reason: 'daemon_restarted' },
    });
  });

  it('puts back a tab the daemon’s engine ran, ended by a restart, as that engine’s', async () => {
    const heard: ChatHost[] = [];
    const stop = onHostRestored((_, restored) => heard.push(restored));
    const chat = { instance: view.instance.id, session: '33333333-2222-4333-8444-555555555555' };
    await restore([
      host(
        { id: 'ran', order: 0, isActive: true, resume: chat.session },
        { state: { kind: 'ended', endedBy: 'daemon_restarted' }, engine: 'daemon', chat },
      ),
    ]);
    stop();
    // The chat side reads its record as the daemon engine's, and [繼續] takes the session up.
    expect(heard.map((restored) => [restored.engine, restored.chat])).toEqual([['daemon', chat]]);
    expect(state().tabs.ran).toMatchObject({
      phase: 'exited',
      resume: chat.session,
      held: { kind: 'ended', reason: 'daemon_restarted' },
    });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(attaches()).toHaveLength(0);
  });

  it('leaves no row of a new conversation nothing was said in, as if it had been closed', async () => {
    const ended = { state: { kind: 'ended', endedBy: 'daemon_restarted' } } as const;
    const blank = (order: number, isActive: boolean) =>
      host({ id: 'new', order, isActive }, { ...ended, isBlank: true });
    const heard: string[] = [];
    const stop = onHostRestored((tabId) => heard.push(tabId));
    const beside = await restore([
      host({ id: 'before', order: 0 }, ended),
      blank(1, true),
      host({ id: 'after', order: 2 }, ended),
    ]);
    expect(state().order[slot]).toEqual(['before', 'after']);
    expect(state().active[slot]).toBe('after');
    expect(heard).toEqual(['before', 'after']);
    expect(ends(beside)).toEqual([['chatHost.end', { host: 'host-new' }]]);
    expect(chatHostOf('new')).toBeNull();
    stop();

    state().closeAll();
    let notes: FolderNotes = { noted: {}, opened: {} };
    const stopNotes = useTerminalStore.subscribe((now, before) => {
      notes = notesAfter(notes, now, before);
    });
    const alone = await restore([blank(0, true)]);
    stopNotes();
    expect(state().order[slot]).toEqual([]);
    expect(state().active[slot]).toBeNull();
    expect(ends(alone)).toHaveLength(1);
    // The account stays in its folder, where the next one opens.
    expect(notes.noted[slot]?.path).toBe('/Users/me/Developer/app');
  });

  it('puts back a tab whose host the service gives in a second answer', async () => {
    const over = { state: { kind: 'ended', endedBy: 'daemon_restarted' } } as const;
    await restore(
      [
        host({ id: 'runs', order: 1, isActive: true }),
        host({ id: 'newer', order: 2 }, { ...over, next: 'p1' }),
      ],
      [host({ id: 'older', order: 0 }, over)],
    );
    expect(state().order[slot]).toEqual(['older', 'runs', 'newer']);
    expect(chatHostOf('older')?.id).toBe('host-older');
    expect(state().tabs.older).toMatchObject({
      phase: 'exited',
      held: { kind: 'ended', reason: 'daemon_restarted' },
    });
  });

  it('takes both answers together for a tab with several hosts, as if they came in one', async () => {
    const over = { state: { kind: 'ended', endedBy: 'daemon_restarted' } } as const;
    const older = host({ id: 'tab' }, { ...over, id: 'older' });
    const newer = host({ id: 'tab' }, { ...over, id: 'newer', next: 'p1' });
    const alone = await restore([newer], [older]);
    expect(chatHostOf('tab')?.id).toBe('older');
    expect(ends(alone)).toEqual([['chatHost.end', { host: 'newer' }]]);
    state().closeAll();
    resetChatHosts();

    const beside = await restore([newer, host({ id: 'tab' }, { id: 'runs' })], [older]);
    expect(chatHostOf('tab')?.id).toBe('runs');
    expect(ends(beside)).toEqual([
      ['chatHost.end', { host: 'older' }],
      ['chatHost.end', { host: 'newer' }],
    ]);
  });

  it('attaches at most four at once, the tab on screen first', async () => {
    await restore(
      Array.from({ length: 6 }, (_, order) =>
        host({ id: `tab-${order}`, order, ...(order === 5 ? { isActive: true } : {}) }),
      ),
    );
    await vi.waitFor(() => expect(attaches()).toHaveLength(4));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(attaches()).toHaveLength(4);
    expect(attaches()[0]?.params).toMatchObject({ host: 'host-tab-5' });
    const first = attaches()[0] as Stream;
    first.handlers.onEvent({ replay: { from: 0, next: 0, snapshot: 0 } });
    first.handlers.onEvent({ live: { next: 0 } });
    await vi.waitFor(() => expect(attaches()).toHaveLength(5));
  });

  it('offers to continue a conversation another version opened, without watching it', async () => {
    await restore([host({ id: 'old', order: 0 }, { appVersion: '0.9.0' })]);
    expect(state().tabs.old).toMatchObject({
      phase: 'exited',
      held: { kind: 'ended', reason: 'otherVersion' },
    });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(attaches()).toHaveLength(0);
  });

  it('leaves the window’s other tabs as they are', async () => {
    const shell = state().openTab(slot, 'shell', '/Users/me/Developer/app');
    const before = state().tabs[shell];
    await restore([host({ id: 'chat', order: 0, isActive: true })]);
    expect(state().order[slot]).toEqual(['chat', shell]);
    expect(state().tabs[shell]).toBe(before);
    // A tab was on screen already: it stays there.
    expect(state().active[slot]).toBe(shell);
  });

  it('does not bring back a tab closed while the service could not be told, and ends it', async () => {
    const hosts = [host({ id: 'closed', order: 0 }), host({ id: 'open', order: 1 })];
    const fake = service(hosts);
    await fake.connect();
    expect(state().order[slot]).toEqual(['closed', 'open']);
    fake.link.isUp = false;
    closeTab('closed');
    await vi.waitFor(() => expect(ends(fake)).toHaveLength(1));
    await fake.connect();
    expect(state().order[slot]).toEqual(['open']);
    expect(ends(fake)).toEqual([['chatHost.end', { host: 'host-closed' }]]);
    // Ended, it is not asked for again.
    hosts.shift();
    await fake.connect();
    expect(ends(fake)).toEqual([]);
  });

  it('watches a tab again whose stream the connection took along, or says it ended', async () => {
    const { client } = fakeClient();
    const cut = state().openTab(slot, 'claude', '/Users/me/Developer/app', { chat: true });
    const gone = state().openTab(slot, 'claude', '/Users/me/Developer/app', { chat: true });
    const disconnected = { code: 'disconnected' as const, message: 'lost' };
    for (const id of [cut, gone]) {
      holdChatHost(id, host({ id }), client);
      state().updateTab(id, { phase: 'failed', error: disconnected });
    }
    await restore([
      host({ id: cut }),
      host({ id: gone }, { state: { kind: 'ended', endedBy: 'instance_stopping' } }),
    ]);
    await vi.waitFor(() => expect(attaches()).toHaveLength(1));
    expect(attaches()[0]?.params).toMatchObject({ host: `host-${cut}` });
    expect(state().tabs[gone]).toMatchObject({
      phase: 'exited',
      error: null,
      held: { kind: 'ended', reason: 'instance_stopping' },
    });
    expect(state().order[slot]).toEqual([cut, gone]);
  });

  describe('a tab whose last start failed: a live host nothing ran in, beside the one it left', () => {
    const chat = { instance: view.instance.id, session: '33333333-2222-4333-8444-555555555555' };
    const left = (id: string) =>
      host(
        { id, order: 0 },
        {
          id: 'left',
          state: { kind: 'ended', endedBy: 'daemon_restarted' },
          terminal: null,
          engine: 'daemon',
          chat,
        },
      );
    const fresh = (id: string) => host({ id, order: 0 }, { id: 'fresh', terminal: null });

    it('goes on with what it left, which ends once, after that', async () => {
      const first = await restore([left('tab'), fresh('tab')]);
      expect(chatHostOf('tab')?.id).toBe('fresh');
      expect(state().tabs.tab?.phase).toBe('exited');
      expect(chatLeftBy('tab')).toEqual(chat);
      // The connection coming back finds both once more.
      const again = await restore([left('tab'), fresh('tab')]);
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect([...ends(first), ...ends(again)]).toEqual([]);
      releaseLeftHosts('tab');
      await vi.waitFor(() => expect(ends(first)).toEqual([['chatHost.end', { host: 'left' }]]));
      expect(ends(again)).toEqual([]);
    });

    it('ends what it left when it closes', async () => {
      const fake = await restore([left('tab'), fresh('tab')]);
      state().closeTab('tab');
      await vi.waitFor(() => expect(ends(fake)).toEqual([['chatHost.end', { host: 'left' }]]));
    });

    it('does not come back from either, closed while the service could not be told', async () => {
      const fake = service([left('tab'), fresh('tab')]);
      await fake.connect();
      fake.link.isUp = false;
      closeTab('tab');
      await vi.waitFor(() => expect(ends(fake)).toHaveLength(2));
      await fake.connect();
      expect(state().tabs).toEqual({});
      expect(ends(fake)).toEqual([
        ['chatHost.end', { host: 'left' }],
        ['chatHost.end', { host: 'fresh' }],
      ]);
    });

    it('moves to the live one it never heard of, still in the window', async () => {
      const id = state().openTab(slot, 'claude', '/Users/me/Developer/app', { chat: true });
      holdChatHost(id, left(id), fakeClient().client);
      state().updateTab(id, { phase: 'failed', error: { code: 'disconnected', message: 'lost' } });
      const fake = await restore([left(id), fresh(id)]);
      expect(chatHostOf(id)?.id).toBe('fresh');
      expect(chatLeftBy(id)).toEqual(chat);
      expect(state().tabs[id]).toMatchObject({ phase: 'exited', error: null });
      expect(ends(fake)).toEqual([]);
    });
  });

  it('ends no host a tab of the window holds, though it says that its tab was closed', async () => {
    const id = state().openTab(slot, 'claude', '/Users/me/Developer/app', { chat: true });
    const closing = host({ id: 'closed', isClosing: true });
    holdChatHost(id, closing, fakeClient().client);
    const { client } = await restore([closing]);
    expect(client.call).not.toHaveBeenCalledWith('chatHost.end', expect.anything());
    expect(chatHostOf(id)?.id).toBe(closing.id);
  });

  it('ends the host of a tab that was closed, and puts nothing back from an older service', async () => {
    const { client } = await restore([host({ id: 'closed', order: 0, isClosing: true })]);
    expect(client.call).toHaveBeenCalledWith('chatHost.end', { host: 'host-closed' });
    expect(state().tabs).toEqual({});
    const older = new DaemonError(apiError('invalid_request', 'unknown method "chatHost.list"'));
    await expect(restore(older)).resolves.toBeDefined();
    expect(state().tabs).toEqual({});
  });

  describe('hosts that could not be read', () => {
    /** A service whose reads end with `failures` first, then with one tab's host. */
    function failing(...failures: ErrorCode[]) {
      const { client } = fakeClient((method) => {
        if (method !== 'chatHost.list') return null;
        const code = failures.shift();
        if (code) throw new DaemonError(apiError(code, 'no hosts'));
        return [host({ id: 'kept' }, { state: { kind: 'ended', endedBy: 'daemon_restarted' } })];
      });
      const connect = () =>
        restoreHeldTabs({
          client,
          appVersion: '1.0.0',
          instances: [view],
          targetFor: (instance) => targetOf(client, instance),
        });
      return { client, connect };
    }

    beforeEach(() => vi.useFakeTimers());
    afterEach(() => vi.useRealTimers());

    it('are read again a few seconds later, until their tabs are back', async () => {
      const { client, connect } = failing('internal', 'busy');
      await connect();
      expect(state().tabs).toEqual({});
      await vi.advanceTimersByTimeAsync(2_000);
      expect(client.call).toHaveBeenCalledTimes(2);
      expect(state().tabs).toEqual({});
      await vi.advanceTimersByTimeAsync(5_000);
      expect(Object.keys(state().tabs)).toEqual(['kept']);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(client.call).toHaveBeenCalledTimes(3);
    });

    it('are read again from the first answer on when a later one failed, no tab back before', async () => {
      const over = { state: { kind: 'ended', endedBy: 'daemon_restarted' } } as const;
      let isFailing = true;
      const { client } = fakeClient((method, params) => {
        if (method !== 'chatHost.list') return null;
        const isFirst = !(params as ChatHostQuery).after;
        if (isFirst) return [host({ id: 'newer' }, { ...over, next: 'p1' })];
        if (isFailing) throw new DaemonError(apiError('internal', 'no hosts'));
        return [host({ id: 'older' }, over)];
      });
      await restoreHeldTabs({
        client,
        appVersion: '1.0.0',
        instances: [view],
        targetFor: (instance) => targetOf(client, instance),
      });
      expect(state().tabs).toEqual({});
      isFailing = false;
      await vi.advanceTimersByTimeAsync(2_000);
      expect(Object.keys(state().tabs).sort()).toEqual(['newer', 'older']);
    });

    it.each(['invalid_request', 'disconnected'] as const)(
      'are left alone when the service has none or went away: %s',
      async (code) => {
        const { client, connect } = failing(code);
        await connect();
        await vi.advanceTimersByTimeAsync(60_000);
        expect(client.call).toHaveBeenCalledTimes(1);
      },
    );

    it('are read at once when the connection comes back, and not twice', async () => {
      const { client, connect } = failing('internal');
      await connect();
      await connect();
      expect(Object.keys(state().tabs)).toEqual(['kept']);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(client.call).toHaveBeenCalledTimes(2);
    });
  });
});
