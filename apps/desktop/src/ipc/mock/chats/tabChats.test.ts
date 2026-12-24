import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toApiError } from '../../errors';
import { MOCK_NEWER_MODELS } from '../claudeModels';
import { HOME, ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { command, openTab, PaneWatch, send, TabWatch } from './tabTestKit';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);
const refusalOf = (promise: Promise<unknown>) =>
  promise.then(
    () => null,
    (error: unknown) => toApiError(error),
  );

/** A tab whose `claude` said hello, watched by its view and its terminal pane. */
async function readyTab(options: Parameters<typeof openTab>[1] = {}) {
  const tab = await openTab(connection, options);
  const watch = new TabWatch(connection, tab.chat);
  await pass(1000);
  const pane = new PaneWatch(connection, tab.host);
  await pass(200);
  return { ...tab, watch, pane };
}

const hostOf = async (id: string) =>
  (await connection.client.call('chatHost.list', {})).find((host) => host.id === id);

describe('a chat tab on the mock daemon’s engine', () => {
  it('says hello with what it can do, and no engine switch any more', async () => {
    const hello = await connection.client.call('chat.hello', { protocol: 1, capabilities: [] });
    expect(hello).toMatchObject({ protocol: 1, minProtocol: 1 });
    expect(hello.capabilities).toEqual(expect.arrayContaining(['terminal', 'fullAccess']));
    expect(hello).not.toHaveProperty('engine');
  });

  it('takes the tab’s host, starts claude in its terminal in the mode asked, and answers', async () => {
    const tab = await readyTab({ mode: 'plan' });
    expect(await hostOf(tab.host)).toMatchObject({
      engine: 'daemon',
      chat: tab.chat,
      state: { kind: 'live' },
      terminal: { state: { kind: 'running' } },
      bridge: null,
    });
    expect(tab.watch.viewer).toBe('main:tab');
    expect(tab.watch.controls?.mode).toBe('plan');
    expect(tab.watch.cli).toMatch(/^2\.1\./);
    expect(tab.pane.text()).toContain('plan mode on');

    expect(await command(connection, tab.chat, send('hello'))).toEqual({ outcome: 'done' });
    expect(tab.watch.status?.state).toBe('replying');
    await pass(10_000);
    expect(tab.watch.shown()).toEqual([
      'user:hello',
      expect.stringMatching(/^assistant:收到：「hello」/),
      'turnEnd:done',
    ]);
    expect(tab.watch.status?.state).toBe('idle');
    const { live } = await connection.client.call('chat.list', {});
    expect(live).toContainEqual(expect.objectContaining({ chat: tab.chat, title: 'hello' }));
  });

  it('starts as the account’s settings say, and nobody switches back to that', async () => {
    window.history.replaceState(null, '', '/?accountMode=dontAsk');
    const tab = await readyTab().finally(() => window.history.replaceState(null, '', '/'));
    expect(tab.watch.controls?.mode).toBe('dontAsk');
    expect(tab.pane.text()).toContain("don't ask on");
    const setMode = (mode: 'default' | 'dontAsk') =>
      command(connection, tab.chat, { kind: 'setMode', mode, confirmDangerous: false });
    expect(await setMode('default')).toEqual({ outcome: 'done' });
    expect(tab.watch.controls?.mode).toBe('default');
    expect(await refusalOf(setMode('dontAsk'))).toMatchObject({ params: { reason: 'notOffered' } });
    expect(tab.watch.controls?.mode).toBe('default');
  });

  it('sends the first message once claude said hello, from the queue', async () => {
    const tab = await openTab(connection, { text: '開始吧' });
    const watch = new TabWatch(connection, tab.chat);
    await pass(10);
    expect(watch.queue.map((entry) => entry.text)).toEqual(['開始吧']);
    await pass(5000);
    expect(watch.queue).toEqual([]);
    expect(watch.shown()[0]).toBe('user:開始吧');
  });

  it('queues a message while a turn runs, and sends it once the turn ended', async () => {
    const tab = await readyTab();
    await command(connection, tab.chat, send('慢一點做'));
    expect(await command(connection, tab.chat, send('然後呢'))).toEqual({
      outcome: 'queued',
      position: 1,
    });
    expect(tab.watch.queue.map((entry) => entry.text)).toEqual(['然後呢']);
    await pass(14_000);
    expect(tab.watch.queue).toEqual([]);
    const said = tab.watch.items.flatMap(({ body }) => (body.kind === 'user' ? [body] : []));
    expect(said.map((body) => [body.text, body.fromQueue])).toEqual([
      ['慢一點做', false],
      ['然後呢', true],
    ]);
  });

  it('stops a turn where it is, and takes an answer to the card a turn waits on', async () => {
    const tab = await readyTab();
    await command(connection, tab.chat, send('slow'));
    await pass(2000);
    await command(connection, tab.chat, { kind: 'stop' });
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:stopped');

    await command(connection, tab.chat, send('跑測試需要權限'));
    await pass(1000);
    expect(tab.watch.status).toMatchObject({ state: 'needsApproval', need: { kind: 'approval' } });
    const card = tab.watch.items.find((item) => item.body.kind === 'card');
    await command(connection, tab.chat, {
      kind: 'answer',
      card: card?.id ?? '',
      answer: { kind: 'permission', decision: 'allow' },
    });
    await pass(5000);
    expect(tab.watch.shown().slice(-4)).toEqual([
      'card:permission:answered',
      'tool',
      expect.stringContaining('14 個全部通過'),
      'turnEnd:done',
    ]);
  });
});

describe('the models of a mock conversation', () => {
  it('are what Claude Code offers, for one taken up too, and follow a newer one', async () => {
    const resume = { session: 'f2a6d7b0-0000-4000-8000-000000000001', isFork: true };
    const tab = await readyTab({ resume, model: 'opus' });
    const named = () => tab.watch.controls?.models?.map((model) => model.label);
    expect(named()?.slice(0, 4)).toEqual(['Opus 5.6', 'Fable 5.2', 'Sonnet 5.6', 'Haiku 5.5']);
    expect(tab.watch.controls?.model).toBe('claude-opus-5-6');
    connection.scenarios.claudeCodeOffers(MOCK_NEWER_MODELS);
    await pass(10);
    expect(named()?.[0]).toBe('Opus 6');
  });
});

describe('switching full access in the mock', () => {
  it('starts claude again each way: the pane hears relaunching and relaunched, never exit', async () => {
    const tab = await readyTab();
    await command(connection, tab.chat, {
      kind: 'setMode',
      mode: 'bypass',
      confirmDangerous: true,
    });
    expect(tab.watch.controls).toMatchObject({ mode: 'default', switching: { mode: 'bypass' } });
    expect(tab.pane.kinds()).toContain('relaunching');
    expect((await hostOf(tab.host))?.state.kind).toBe('live');
    await pass(1000);
    expect(tab.watch.controls?.mode).toBe('bypass');
    expect(tab.watch.controls?.switching).toBeUndefined();
    expect(tab.pane.heard).toContainEqual({ detached: { reason: 'relaunched' } });
    expect(tab.pane.attaches).toBe(2);
    expect(tab.pane.text()).toContain('bypass permissions on');

    await command(connection, tab.chat, {
      kind: 'setMode',
      mode: 'default',
      confirmDangerous: false,
    });
    expect(tab.watch.controls?.switching).toEqual({ mode: 'default' });
    await pass(1000);
    expect(tab.watch.controls).toMatchObject({ mode: 'default' });
    expect(tab.watch.controls?.switching).toBeUndefined();
    expect(tab.pane.attaches).toBe(3);
    expect(tab.pane.kinds().filter((kind) => kind === 'relaunching')).toHaveLength(2);
    expect(tab.pane.kinds()).not.toContain('exit');
    expect(tab.watch.ended).toBeNull();
  });

  it('turns a second switch away while the first is on its way, and a plain one goes at once', async () => {
    const tab = await readyTab();
    await command(connection, tab.chat, {
      kind: 'setMode',
      mode: 'bypass',
      confirmDangerous: true,
    });
    const second = await refusalOf(
      command(connection, tab.chat, { kind: 'setMode', mode: 'plan', confirmDangerous: false }),
    );
    expect(second).toMatchObject({ code: 'busy', params: { reason: 'switching' } });
    const model = await refusalOf(
      command(connection, tab.chat, { kind: 'setModel', model: 'sonnet' }),
    );
    expect(model).toMatchObject({ code: 'busy', params: { reason: 'switching' } });
    await pass(1000);

    await command(connection, tab.chat, {
      kind: 'setMode',
      mode: 'bypass',
      confirmDangerous: true,
    });
    expect(tab.watch.controls?.switching).toBeUndefined();
    const plain = await openTab(connection);
    const plainWatch = new TabWatch(connection, plain.chat);
    await pass(1000);
    await command(connection, plain.chat, {
      kind: 'setMode',
      mode: 'acceptEdits',
      confirmDangerous: false,
    });
    expect(plainWatch.controls).toMatchObject({ mode: 'acceptEdits' });
    expect(plainWatch.controls?.switching).toBeUndefined();
    const unconfirmed = await refusalOf(
      command(connection, plain.chat, { kind: 'setMode', mode: 'bypass', confirmDangerous: false }),
    );
    expect(unconfirmed?.code).toBe('invalid_request');
  });

  it('goes back to the mode it had when the new claude ends before its hello', async () => {
    const tab = await readyTab({ mode: 'acceptEdits' });
    connection.scenarios.failNextRelaunch();
    await command(connection, tab.chat, {
      kind: 'setMode',
      mode: 'bypass',
      confirmDangerous: true,
    });
    await pass(150);
    expect(tab.watch.controls?.switching).toEqual({ mode: 'bypass' });
    await pass(400);
    expect(tab.watch.shown()).toContain('notice:mode_switch_failed:bypass');
    expect(tab.watch.controls?.switching).toEqual({ mode: 'acceptEdits' });
    await pass(1000);
    expect(tab.watch.controls).toMatchObject({ mode: 'acceptEdits' });
    expect(tab.watch.controls?.switching).toBeUndefined();
    expect(tab.pane.text()).toContain('Error: could not resume the session');
    expect(tab.pane.kinds()).not.toContain('exit');
    expect(tab.pane.attaches).toBe(3);
    expect(tab.watch.ended).toBeNull();
    // Only the next one failed.
    await command(connection, tab.chat, {
      kind: 'setMode',
      mode: 'bypass',
      confirmDangerous: true,
    });
    await pass(1000);
    expect(tab.watch.controls?.mode).toBe('bypass');
  });

  it('refuses a full-access start the person did not confirm', async () => {
    const refusal = await refusalOf(openTab(connection, { mode: 'bypass' }));
    expect(refusal?.code).toBe('invalid_request');
    const confirmed = await openTab(connection, { mode: 'bypass', confirmDangerous: true });
    expect(confirmed.chat.session).toBeTruthy();
  });
});

describe('a taken-up conversation in the mock', () => {
  const PAST = 'f2a6d7b0-0000-4000-8000-000000000001';

  it('opens on a snapshot of nothing yet, with its past a page at a time', async () => {
    const tab = await openTab(connection, { resume: { session: PAST, isFork: false } });
    expect(tab.chat.session).toBe(PAST);
    const watch = new TabWatch(connection, tab.chat);
    await pass(10);
    expect(watch.items).toEqual([]);
    expect(watch.earlier).toBe('hn');
    const newest = connection.client.call('chat.items', { chat: tab.chat, cursor: 'hn' });
    await pass(1300);
    const page = await newest;
    expect(page.items.map((item) => item.body.kind)).toEqual(['user', 'tool', 'assistant', 'user']);
    const older = connection.client.call('chat.items', {
      chat: tab.chat,
      cursor: page.earlier ?? '',
    });
    await pass(1300);
    expect((await older).earlier).toBeUndefined();
    const again = await refusalOf(
      openTab(connection, { resume: { session: PAST, isFork: false } }),
    );
    expect(again?.code).toBe('conversation_in_use');
  });

  it('has no past when nothing was said in it before it ended', async () => {
    const { chat } = await readyTab();
    const stopping = connection.chatHosts.stopAccounts([chat.instance]);
    await pass(500);
    await stopping;
    const resume = { session: chat.session, isFork: false };
    const again = await openTab(connection, { resume });
    const watch = new TabWatch(connection, again.chat);
    await pass(10);
    expect(again.chat).toEqual(chat);
    expect(watch.earlier).toBeUndefined();
  });

  it('fails the first page once when the developer page says the record cannot be read', async () => {
    connection.scenarios.resumedPast('failsOnce');
    const tab = await openTab(connection, { resume: { session: PAST, isFork: false } });
    const first = refusalOf(connection.client.call('chat.items', { chat: tab.chat, cursor: 'hn' }));
    await pass(1300);
    expect((await first)?.code).toBe('internal');
    const second = connection.client.call('chat.items', { chat: tab.chat, cursor: 'hn' });
    await pass(1300);
    expect((await second).items).toHaveLength(4);
  });

  it('names a fork once its claude said hello, and its viewers follow it there', async () => {
    const tab = await openTab(connection, { resume: { session: PAST, isFork: true } });
    expect(tab.chat.session).not.toBe(PAST);
    const watch = new TabWatch(connection, tab.chat);
    await pass(1000);
    expect(watch.followed?.session).toBeTruthy();
    expect(watch.followed?.session).not.toBe(tab.chat.session);
    expect(watch.earlier).toBe('hn');
    expect((await hostOf(tab.host))?.chat).toEqual(watch.followed);
  });
});

describe('a chat tab’s questions to its bridge in the mock', () => {
  it('lists files for @, the worktrees of its repository, past sessions, and copies its own', async () => {
    const tab = await readyTab();
    const ask = (question: object) =>
      connection.client.call('chat.ask', { chat: tab.chat, question: question as never });
    const files = ask({ type: 'list_files', query: 'auth', limit: 5 });
    await pass(500);
    expect((await files).replies[0]).toMatchObject({ type: 'files', isPartial: false });
    const worktrees = ask({ type: 'list_worktrees', detail: false });
    await pass(500);
    expect((await worktrees).replies[0]).toMatchObject({ type: 'worktree_list' });
    const sessions = ask({ type: 'list_sessions' });
    await pass(500);
    expect((await sessions).replies[0]).toMatchObject({ type: 'history_list' });

    await command(connection, tab.chat, send('第一句'));
    await pass(5000);
    const said = tab.watch.items.find((item) => item.body.kind === 'user')?.body;
    const ref = said?.kind === 'user' ? (said.ref ?? '') : '';
    const before = ask({ type: 'copy_session', id: tab.chat.session, at: ref, mode: 'before' });
    const all = ask({ type: 'copy_session', id: tab.chat.session, at: null, mode: 'all' });
    await pass(200);
    expect((await before).replies).toEqual([
      { type: 'session_copied', id: null, prompt: '第一句', images: 0 },
    ]);
    expect((await all).replies[0]).toMatchObject({
      type: 'session_copied',
      id: expect.any(String),
    });

    connection.scenarios.failNextFileList();
    const failed = ask({ type: 'list_files', query: '', limit: 5 });
    await pass(500);
    expect((await failed).replies).toEqual([{ type: 'files_failed' }]);
  });

  it('ends the conversation with its host, and fails a claude the CLI would not start', async () => {
    const tab = await readyTab();
    await connection.client.call('chatHost.end', { host: tab.host });
    expect(tab.watch.ended).toBe('exited');
    expect(tab.watch.status?.state).toBe('finished');

    connection.scenarios.failNextWorktree();
    const failing = await openTab(connection, { worktreeStart: { name: 'try-this' } });
    const watch = new TabWatch(connection, failing.chat);
    const pane = new PaneWatch(connection, failing.host);
    await pass(1000);
    expect(watch.ended).toBe('failed');
    expect(pane.text()).toContain('Error creating worktree');
    expect(pane.kinds()).toContain('exit');
  });

  it('ends with its host when its account does not start', async () => {
    connection.scenarios.disks('missing');
    const folder = `${HOME}/Research/papers`;
    const tab = await openTab(connection, { instance: ids.research, folder });
    await pass(10);
    const watch = new TabWatch(connection, tab.chat);
    await pass(10);
    expect(watch.status?.state).toBe('failed');
    expect(await hostOf(tab.host)).toMatchObject({
      state: { kind: 'ended' },
      terminal: null,
      bridge: { state: { kind: 'failed', error: { code: 'disk_missing' } } },
    });
  });

  it('is blank once it ended, when it was new and nothing was said in it nor waits', async () => {
    const untouched = await readyTab();
    const spoken = await readyTab();
    command(connection, spoken.chat, send('hello'));
    const named = await readyTab();
    const { instance, session } = named.chat;
    await connection.client.call('conversations.rename', { instance, session, title: 'Notes' });
    const waiting = await openTab(connection, { text: 'first words' });
    const blank = async () => {
      const hosts = await connection.client.call('chatHost.list', {});
      return hosts.filter((host) => host.isBlank).map((host) => host.id);
    };
    expect(await blank()).toEqual([]);
    connection.chatHosts.hosts.daemonRestarted();
    const hosts = await connection.client.call('chatHost.list', {});
    expect(hosts.map((host) => host.id)).toContain(waiting.host);
    expect(await blank()).toEqual([untouched.host]);
  });

  it('ends with its account, and is gone with a daemon that restarted', async () => {
    const tab = await readyTab();
    const sessions = await connection.client.call('instance.sessions', {
      instance: tab.chat.instance,
    });
    expect(sessions.some((one) => one.client === 'gui' && one.kind === 'claude')).toBe(true);
    const stopping = connection.chatHosts.stopAccounts([tab.chat.instance]);
    await pass(500);
    await stopping;
    expect(tab.watch.ended).toBe('exited');
    expect(tab.pane.kinds()).toEqual(expect.arrayContaining(['notice', 'exit']));
    expect((await hostOf(tab.host))?.state).toEqual({
      kind: 'ended',
      endedBy: 'instance_stopping',
    });

    const other = await readyTab({ instance: ids.personal });
    connection.chatHosts.leaveApp();
    expect(other.watch.endedWith?.code).toBe('disconnected');
    connection.chatHosts.hosts.daemonRestarted();
    connection.chatHosts.returnApp(10);
    await pass(10);
    const again = new TabWatch(connection, other.chat);
    await pass(10);
    expect(again.endedWith?.code).toBe('not_found');
    expect((await hostOf(other.host))?.state).toEqual({
      kind: 'ended',
      endedBy: 'daemon_restarted',
    });
  });
});
