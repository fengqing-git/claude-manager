import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost, type Stream, targetOf } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { onHostRestored, resetHostRestore, restoreHeldTabs } from './hostRestore';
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

async function restore(hosts: ChatHost[] | Error) {
  const fake = fakeClient((method) => {
    if (method !== 'chatHost.list') return null;
    if (hosts instanceof Error) throw hosts;
    return hosts;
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

const attaches = () => streams.filter((stream) => stream.kind === 'attach');
const state = () => useTerminalStore.getState();

afterEach(() => {
  // Attaches still out end, so the next test has the queue to itself.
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

  it('ends the host of a tab that was closed, and puts nothing back from an older service', async () => {
    const { client } = await restore([host({ id: 'closed', order: 0, isClosing: true })]);
    expect(client.call).toHaveBeenCalledWith('chatHost.end', { host: 'host-closed' });
    expect(state().tabs).toEqual({});
    await expect(restore(new Error('unknown method chatHost.list'))).resolves.toBeDefined();
    expect(state().tabs).toEqual({});
  });
});
