import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toApiError } from '../errors';
import {
  type AttachParams,
  type ChatHost,
  type DaemonEvent,
  RESET_CONFIRMATION,
  type StreamEvent,
} from '../types';
import { APP as CWD } from './chats/tabTestKit';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection;

const PARAMS: AttachParams = {
  instance: ids.work,
  program: { shell: { argv: null } },
  cwd: CWD,
  tty: { cols: 100, rows: 30, term: 'xterm-256color' },
  env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '1.0.0' },
  origin: 'Claude Manager',
  clipboard: true,
};
const RECORD = { v: 1, tab: { id: 'tab-1', order: 0, title: 'app' } };

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** A window watching a stream: what it heard, in order, output as text. */
function viewer() {
  const heard: (string | StreamEvent)[] = [];
  const decoder = new TextDecoder();
  return {
    heard,
    handlers: {
      onEvent: (event: StreamEvent) => heard.push(event),
      onData: (data: Uint8Array) => heard.push(decoder.decode(data)),
    },
    /** What it heard by kind: `text`, or the event's name. */
    kinds: () => heard.map((item) => (typeof item === 'string' ? 'text' : Object.keys(item)[0])),
  };
}

const create = (record: Record<string, unknown> = RECORD) =>
  connection.client.call('chatHost.create', { instance: ids.work, cwd: CWD, record });
const list = () => connection.client.call('chatHost.list', {});
const codeOf = (promise: Promise<unknown>) =>
  promise.then(
    () => null,
    (error: unknown) => toApiError(error).code as string,
  );

async function startTerminal(host: ChatHost) {
  const watching = viewer();
  const session = connection.client.startHeldTerminal(
    PARAMS,
    { id: host.id, role: 'terminal' },
    watching.handlers,
  );
  await vi.advanceTimersByTimeAsync(100);
  return { ...watching, session };
}

describe('the mock’s chat hosts', () => {
  it('keep a record under a new revision each change, refuse a stale one, and end', async () => {
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    const host = await create();
    expect(host).toMatchObject({
      instance: ids.work,
      record: RECORD,
      revision: 1,
      appVersion: connection.host.appVersion,
      state: { kind: 'live' },
      terminal: null,
      bridge: null,
    });
    const record = { ...RECORD, chat: { draft: 'hi' } };
    const updated = await connection.client.call('chatHost.update', {
      host: host.id,
      record,
      revision: 1,
    });
    expect(updated).toMatchObject({ revision: 2, record });
    expect(
      await codeOf(
        connection.client.call('chatHost.update', { host: host.id, record, revision: 1 }),
      ),
    ).toBe('conflict');
    await connection.client.call('chatHost.end', { host: host.id });
    expect(await list()).toEqual([]);
    await vi.advanceTimersByTimeAsync(0);
    expect(events).toContainEqual({ event: 'chatHost.removed', data: { id: host.id } });
    expect(events.some((event) => event.event === 'chatHost.changed')).toBe(true);
  });

  it('refuse what the background service would: a folder not shared, a bad record, too many', async () => {
    const outside = connection.client.call('chatHost.create', {
      instance: ids.work,
      cwd: '/Users/me/Desktop',
      record: RECORD,
    });
    expect(await codeOf(outside)).toBe('folder_not_shared');
    expect(await codeOf(create({ v: 1, big: 'x'.repeat(300 * 1024) }))).toBe('invalid_request');
    let deep: Record<string, unknown> = { v: 1 };
    for (let level = 0; level < 40; level += 1) deep = { next: deep };
    expect(await codeOf(create(deep))).toBe('invalid_request');
    for (let count = 0; count < 32; count += 1) await create();
    expect(await codeOf(create())).toBe('chat_limit_reached');
  });

  it('count only the live hosts: ended ones stay, records and all, and hold no place', async () => {
    for (let count = 0; count < 32; count += 1) await create();
    connection.chatHosts.hosts.daemonRestarted();
    for (let count = 0; count < 32; count += 1) await create();
    expect(await codeOf(create())).toBe('chat_limit_reached');
    const hosts = await list();
    expect(hosts).toHaveLength(64);
    const ended = hosts.filter((host) => host.state.kind === 'ended');
    expect(ended).toHaveLength(32);
    expect(ended.every((host) => host.record.v === RECORD.v)).toBe(true);
    connection.chatHosts.hosts.endAll('idle');
    await create();
  });

  it('keep pictures by their header, and refuse anything else', async () => {
    const host = await create();
    const png = btoa(String.fromCharCode(0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a));
    const added = await connection.client.call('chatHost.putImage', { host: host.id, data: png });
    expect(added.mediaType).toBe('image/png');
    expect(
      await connection.client.call('chatHost.image', { host: host.id, image: added.id }),
    ).toEqual({ id: added.id, mediaType: 'image/png', data: png });
    await connection.client.call('chatHost.dropImage', { host: host.id, image: added.id });
    expect(
      await codeOf(connection.client.call('chatHost.image', { host: host.id, image: added.id })),
    ).toBe('not_found');
    expect(
      await codeOf(
        connection.client.call('chatHost.putImage', { host: host.id, data: btoa('hello') }),
      ),
    ).toBe('invalid_request');
  });

  it('run a program on while no window watches, and replay it with its size changes', async () => {
    const host = await create();
    const first = await startTerminal(host);
    expect(first.kinds()).toContain('ready');
    first.session.write('echo first\r');
    first.session.resize(90, 28);
    first.session.write('echo second\r');
    await vi.advanceTimersByTimeAsync(100);
    connection.chatHosts.leaveApp();
    connection.chatHosts.returnApp();
    await vi.advanceTimersByTimeAsync(500);
    const [kept] = await list();
    expect(kept?.state).toEqual({ kind: 'live' });
    expect(kept?.terminal).toMatchObject({
      state: { kind: 'running' },
      size: { cols: 90, rows: 28 },
      hasViewer: false,
    });

    const again = viewer();
    connection.client.attachChatHost({ host: host.id, role: 'terminal' }, again.handlers);
    await vi.advanceTimersByTimeAsync(500);
    const kinds = again.kinds();
    expect(kinds[0]).toBe('replay');
    expect(again.heard[0]).toEqual({
      replay: { from: 0, next: kept?.terminal?.next, snapshot: 0 },
    });
    expect(again.heard[1]).toEqual({ resize: { cols: 100, rows: 30 } });
    expect(kinds).not.toContain('ready');
    const resized = again.heard.findIndex((item) => JSON.stringify(item).includes('"cols":90'));
    const text = (items: typeof again.heard) => items.filter((item) => typeof item === 'string');
    expect(text(again.heard.slice(0, resized)).join('')).toContain('first');
    expect(text(again.heard.slice(resized)).join('')).toContain('second');
    expect(kinds.at(-1)).toBe('live');
  });

  it('let one window watch a role: a new one takes over, and the first hears so', async () => {
    const host = await create();
    const first = await startTerminal(host);
    const second = viewer();
    connection.client.attachChatHost({ host: host.id, role: 'terminal' }, second.handlers);
    await vi.advanceTimersByTimeAsync(500);
    expect(first.heard.at(-1)).toEqual({ detached: { reason: 'taken_over' } });
    expect(second.kinds().at(-1)).toBe('live');
    connection.chatHosts.hosts.takeOver();
    await vi.advanceTimersByTimeAsync(0);
    expect(second.heard.at(-1)).toEqual({ detached: { reason: 'taken_over' } });
  });

  it('let a window that fell behind go, to come back from where it was', async () => {
    const host = await create();
    const first = await startTerminal(host);
    connection.chatHosts.hosts.lag();
    await vi.advanceTimersByTimeAsync(0);
    expect(first.heard.at(-1)).toEqual({ detached: { reason: 'lagged' } });
    const [kept] = await list();
    const next = kept?.terminal?.next ?? 0;
    const again = viewer();
    connection.client.attachChatHost(
      { host: host.id, role: 'terminal', after: next },
      again.handlers,
    );
    await vi.advanceTimersByTimeAsync(500);
    expect(again.heard).toEqual([
      { replay: { from: next, next, snapshot: 0 } },
      { resize: { cols: 100, rows: 30 } },
      { live: { next } },
    ]);
  });

  it('say why a host ended: closed, the service restarted, idle, or its account stopped', async () => {
    const closed = await create();
    (await startTerminal(closed)).session.close();
    expect((await list())[0]?.state).toEqual({ kind: 'ended', endedBy: 'exited' });
    const restarted = await create();
    await startTerminal(restarted);
    // A restarted service knows only the records: what ran ended with it, the rest as before.
    connection.chatHosts.hosts.daemonRestarted();
    expect(await list()).toMatchObject([
      { id: closed.id, state: { kind: 'ended', endedBy: 'exited' }, terminal: null },
      { id: restarted.id, state: { kind: 'ended', endedBy: 'daemon_restarted' }, terminal: null },
    ]);

    const idle = await create();
    await startTerminal(idle);
    connection.chatHosts.hosts.endAll('idle');
    const stopped = await create();
    const watching = await startTerminal(stopped);
    const stopping = connection.chatHosts.stopAccounts([ids.work]);
    await vi.advanceTimersByTimeAsync(500);
    await stopping;
    const states = Object.fromEntries((await list()).map((host) => [host.id, host.state]));
    expect(states[idle.id]).toEqual({ kind: 'ended', endedBy: 'idle' });
    expect(states[stopped.id]).toEqual({ kind: 'ended', endedBy: 'instance_stopping' });
    expect(watching.kinds()).toContain('exit');
  });

  it('refuse to watch, or start in, a host that ended', async () => {
    const host = await create();
    (await startTerminal(host)).session.close();
    const watching = viewer();
    connection.client.attachChatHost({ host: host.id, role: 'terminal' }, watching.handlers);
    const starting = viewer();
    connection.client.startHeldTerminal(
      PARAMS,
      { id: host.id, role: 'terminal' },
      starting.handlers,
    );
    await vi.advanceTimersByTimeAsync(100);
    for (const heard of [watching.heard, starting.heard]) {
      expect(heard).toEqual([{ error: expect.objectContaining({ code: 'not_found' }) }]);
    }
  });

  it('go with their account when it is deleted, and all of them when all data is removed', async () => {
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    const doomed = await create();
    const held = await startTerminal(doomed);
    await create({ v: 1, tab: { id: 'tab-2', order: 1, title: 'app' } });
    const deleting = connection.client.call('instance.delete', {
      id: ids.work,
      confirm: 'claude1',
      deleteProxy: false,
    });
    await vi.advanceTimersByTimeAsync(5000);
    await deleting;
    expect(await list()).toEqual([]);
    expect(events).toContainEqual({ event: 'chatHost.removed', data: { id: doomed.id } });
    expect(held.kinds()).toContain('exit');

    connection.dispose();
    connection = createMockConnection({ live: false, latency: 0 });
    await vi.advanceTimersByTimeAsync(0);
    await create();
    const resetting = connection.client.call('system.reset', { confirm: RESET_CONFIRMATION });
    await vi.advanceTimersByTimeAsync(5000);
    await resetting;
    expect(await list()).toEqual([]);
  });

  it('count a host as another version’s once the app changed', async () => {
    await create();
    connection.chatHosts.hosts.fromOtherVersion('0.0.1');
    expect((await list())[0]?.appVersion).toBe('0.0.1');
  });

  it('end the window’s other sessions when the app goes, and connect again when it is back', async () => {
    const events: DaemonEvent[] = [];
    connection.client.subscribe((event) => events.push(event));
    const plain = viewer();
    connection.client.attachTerminal(PARAMS, plain.handlers);
    const held = await startTerminal(await create());
    await vi.advanceTimersByTimeAsync(100);
    const opened = events.filter((event) => event.event === 'session.opened');
    expect(opened).toHaveLength(2);
    connection.chatHosts.leaveApp();
    await vi.advanceTimersByTimeAsync(0);
    expect(connection.client.connectionState()).toBe('reconnecting');
    connection.chatHosts.returnApp(400);
    await vi.advanceTimersByTimeAsync(400);
    expect(connection.client.connectionState()).toBe('connected');
    // The plain session ended with the window; the held one runs on, its window gone quietly.
    expect((await list())[0]?.terminal).toMatchObject({
      state: { kind: 'running' },
      hasViewer: false,
    });
    expect(plain.kinds().at(-1)).not.toBe('exit');
    expect(held.kinds()).not.toContain('detached');
  });
});

describe('rebuilding in the mock', () => {
  it('says a rebuild is under way until the new claude is there, and counts the ones in a row', async () => {
    const host = await create();
    connection.chatHosts.hosts.rebuild('bridgeEnded');
    expect((await list())[0]?.recovery).toMatchObject({
      state: 'rebuilding',
      cause: 'bridgeEnded',
      attempt: 1,
    });
    connection.chatHosts.hosts.rebuild('bridgeEnded');
    expect((await list())[0]?.recovery?.attempt).toBe(2);
    await vi.advanceTimersByTimeAsync(10);
    const [after] = await list();
    expect(after?.id).toBe(host.id);
    expect(after?.recovery).toBeUndefined();
  });

  it('stops after too many: the programs end, telling the window watching them', async () => {
    const host = await create();
    const watching = await startTerminal(host);
    connection.chatHosts.hosts.stopRebuilding();
    await vi.advanceTimersByTimeAsync(10);
    const [stopped] = await list();
    expect(stopped?.recovery).toMatchObject({ state: 'stopped', attempt: 3 });
    expect(stopped?.state.kind).toBe('ended');
    expect(watching.kinds()).toContain('exit');
  });
});
