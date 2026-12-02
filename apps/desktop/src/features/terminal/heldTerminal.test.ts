import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { holdChatHost, resetChatHosts } from './chatHosts';
import {
  encode,
  fakeClient,
  liveHost,
  type Stream,
  targetOf,
  terminalLog,
  terminals,
} from './heldTestKit';
import {
  connectTerminal,
  disposeTerminal,
  mountTerminal,
  reattachTerminal,
  reconnectTerminal,
} from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

const removals = vi.hoisted(() => new Map<string, Promise<void>>());
vi.mock('@/features/claudeChat/viewer/daemonAsk', async (original) => ({
  ...(await original<typeof import('@/features/claudeChat/viewer/daemonAsk')>()),
  detachedPortSettled: (tabId: string) => removals.get(tabId) ?? null,
}));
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

const CWD = '/Users/me/Developer/app';
const CONFIG = { fontSize: 13, theme: {}, screenReader: false };
let opened: string[] = [];

function openTab(kind: 'claude' | 'shell' = 'claude'): string {
  const id = useTerminalStore.getState().openTab(1, kind, CWD, { chat: kind === 'claude' });
  opened.push(id);
  return id;
}

/** Puts the tab's terminal on screen, in a container it fits to 100×30. */
function show(tabId: string): void {
  const container = document.createElement('div');
  document.body.append(container);
  mountTerminal(tabId, container, CONFIG);
  terminalLog.length = 0;
}

const tabOf = (tabId: string) => useTerminalStore.getState().tabs[tabId];
const lastOf = (streams: Stream[], kind: Stream['kind']) =>
  streams.filter((stream) => stream.kind === kind).at(-1) as Stream;

/** Plays a replay of `parts` (text, or a size as `[cols, rows]`) from `from`, then `live`. */
function replay(stream: Stream, from: number, parts: (string | [number, number])[]) {
  let next = from;
  stream.handlers.onEvent({ replay: { from, next: from, snapshot: 0 } });
  for (const part of parts) {
    if (typeof part === 'string') {
      stream.handlers.onData(encode(part));
      next += encode(part).byteLength;
    } else stream.handlers.onEvent({ resize: { cols: part[0], rows: part[1] } });
  }
  stream.handlers.onEvent({ live: { next } });
}

beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
  terminalLog.length = 0;
});

afterEach(() => {
  for (const id of opened) disposeTerminal(id);
  opened = [];
  useTerminalStore.getState().closeAll();
  resetChatHosts();
  document.body.replaceChildren();
});

describe('a held terminal whose tab closes', () => {
  async function watched(tabId: string) {
    const { client, streams } = fakeClient();
    show(tabId);
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    const stream = streams.at(-1);
    stream?.handlers.onEvent({ live: { next: 0 } });
    await attached;
    return stream?.session;
  }

  it('only lets go: its host ends its `claude`, or the phone goes on with it', async () => {
    const tabId = openTab();
    const session = await watched(tabId);
    disposeTerminal(tabId);
    expect(session?.detach).toHaveBeenCalledTimes(1);
    expect(session?.close).not.toHaveBeenCalled();
  });

  it('ends a plain terminal, which nothing holds', () => {
    const { client, streams } = fakeClient();
    const tabId = useTerminalStore.getState().openTab(1, 'shell', '/work');
    show(tabId);
    connectTerminal(tabId, targetOf(client), { kind: 'shell', cwd: '/work' });
    disposeTerminal(tabId);
    const { session } = lastOf(streams, 'plain');
    expect(session.close).toHaveBeenCalledTimes(1);
    expect(session.detach).not.toHaveBeenCalled();
  });

  it('ends its `claude` for a worktree removed through it, which waits for that', async () => {
    const tabId = openTab();
    const session = await watched(tabId);
    removals.set(tabId, Promise.resolve());
    disposeTerminal(tabId);
    removals.clear();
    expect(session?.close).toHaveBeenCalledTimes(1);
    expect(session?.detach).not.toHaveBeenCalled();
  });
});

describe('a held terminal watched again', () => {
  it('replays what was kept, each size change once what came before it is drawn, then fits', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    show(tabId);
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    expect(tabOf(tabId)).toMatchObject({ phase: 'connecting', held: { kind: 'attaching' } });
    const stream = lastOf(streams, 'attach');
    expect(stream.params).toEqual({ host: 'host-1', role: 'terminal' });
    stream.handlers.onEvent({ replay: { from: 0, next: 10, snapshot: 0 } });
    stream.handlers.onEvent({ resize: { cols: 120, rows: 40 } });
    stream.handlers.onData(encode('hello'));
    stream.handlers.onEvent({ resize: { cols: 90, rows: 30 } });
    stream.handlers.onEvent({ resize: { cols: 1_000_000, rows: 30 } });
    stream.handlers.onData(encode('world'));
    // What the terminal answers to a query in the replay is for a program that had its answer.
    terminals.at(-1)?.input('\x1b[?1;2c');
    stream.handlers.onEvent({ live: { next: 10 } });
    await attached;
    expect(terminalLog).toEqual([
      'reset',
      'resize 120x40',
      'write hello',
      'resize 90x30',
      'write world',
      'resize 100x30',
    ]);
    expect(stream.session.write).not.toHaveBeenCalled();
    // The sizes it went through were the program's long ago; it hears the one it ends at.
    expect(stream.session.resize).toHaveBeenCalledExactlyOnceWith(100, 30);
    expect(tabOf(tabId)).toMatchObject({ phase: 'ready', held: undefined });
    terminals.at(-1)?.input('y');
    expect(stream.session.write).toHaveBeenCalledExactlyOnceWith('y');
  });

  it('attaches out of sight at the size the host has, and tells the program nothing', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    const stream = lastOf(streams, 'attach');
    replay(stream, 0, [[120, 40], 'kept']);
    await attached;
    expect(terminalLog).toEqual(['reset', 'resize 120x40', 'write kept']);
    expect(stream.session.resize).not.toHaveBeenCalled();
    expect(tabOf(tabId)?.phase).toBe('ready');
  });

  it('says so when another window took it over, and hears nothing more', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    show(tabId);
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    const stream = lastOf(streams, 'attach');
    replay(stream, 0, ['shown']);
    await attached;
    stream.handlers.onEvent({ detached: { reason: 'taken_over' } });
    stream.handlers.onData(encode('late'));
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(tabOf(tabId)).toMatchObject({ phase: 'exited', held: { kind: 'takenOver' } });
    expect(terminalLog).not.toContain('write late');
  });

  it('watches again from where it was after falling behind, without starting over', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    show(tabId);
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    const first = lastOf(streams, 'attach');
    replay(first, 0, ['0123456789']);
    await attached;
    first.handlers.onData(encode('abc'));
    first.handlers.onEvent({ detached: { reason: 'lagged' } });
    await vi.waitFor(() => expect(streams.filter((s) => s.kind === 'attach')).toHaveLength(2));
    const second = lastOf(streams, 'attach');
    expect(second.params).toEqual({ host: 'host-1', role: 'terminal', after: 13 });
    expect(tabOf(tabId)).toMatchObject({ phase: 'ready', held: undefined });
    // What is kept starts past what this terminal has: the snapshot draws everything again.
    second.handlers.onEvent({ replay: { from: 20, next: 23, snapshot: 4 } });
    second.handlers.onData(encode('SNAPxyz'));
    second.handlers.onEvent({ live: { next: 23 } });
    second.handlers.onData(encode('!'));
    await vi.waitFor(() => expect(terminalLog.at(-1)).toBe('write !'));
    expect(terminalLog.filter((entry) => entry === 'reset')).toHaveLength(2);
    second.handlers.onEvent({ detached: { reason: 'lagged' } });
    await vi.waitFor(() => expect(streams.filter((s) => s.kind === 'attach')).toHaveLength(3));
    expect(lastOf(streams, 'attach').params).toMatchObject({ after: 24 });
  });

  it('keeps the tab through a relaunch and watches the new `claude` from a clean screen', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    show(tabId);
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    const first = lastOf(streams, 'attach');
    replay(first, 0, ['old claude']);
    await attached;
    // Full access: the old `claude` ends, and the conversation goes on in a new one.
    first.handlers.onEvent({ relaunching: {} });
    await vi.waitFor(() => expect(tabOf(tabId)?.held).toEqual({ kind: 'relaunching' }));
    expect(tabOf(tabId)?.phase).toBe('ready');
    first.handlers.onEvent({ detached: { reason: 'relaunched' } });
    await vi.waitFor(() => expect(streams.filter((s) => s.kind === 'attach')).toHaveLength(2));
    const second = lastOf(streams, 'attach');
    expect(second.params).toEqual({ host: 'host-1', role: 'terminal' });
    expect(tabOf(tabId)).toMatchObject({ phase: 'ready', held: { kind: 'relaunching' } });
    expect(terminalLog.filter((entry) => entry === 'reset')).toHaveLength(2);
    replay(second, 0, ['new claude']);
    await vi.waitFor(() => expect(tabOf(tabId)?.held).toBeUndefined());
    expect(tabOf(tabId)?.phase).toBe('ready');
    expect(terminals.at(-1)?.screen).toBe('new claude');
    terminals.at(-1)?.input('y');
    expect(second.session.write).toHaveBeenCalledExactlyOnceWith('y');
    expect(first.session.write).not.toHaveBeenCalled();
  });

  it('ends the tab only when no `claude` follows the one it waited for', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    show(tabId);
    const attached = reattachTerminal(tabId, targetOf(client), 'host-1');
    const stream = lastOf(streams, 'attach');
    replay(stream, 0, ['shown']);
    await attached;
    stream.handlers.onEvent({ relaunching: {} });
    await vi.waitFor(() => expect(tabOf(tabId)?.held).toEqual({ kind: 'relaunching' }));
    stream.handlers.onEvent({ exit: { code: 1 } });
    expect(tabOf(tabId)).toMatchObject({ phase: 'exited', exitCode: 1, held: undefined });
    expect(streams.filter((s) => s.kind === 'attach')).toHaveLength(1);
  });

  it('says its programs ended when the host is gone by the time it attaches', async () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    holdChatHost(
      tabId,
      liveHost({ id: tabId }, { state: { kind: 'ended', endedBy: 'idle' } }),
      client,
    );
    const attached = reattachTerminal(tabId, targetOf(client), `host-${tabId}`);
    lastOf(streams, 'attach').handlers.onEvent({
      error: { code: 'not_found', message: 'gone' },
    });
    await attached;
    expect(tabOf(tabId)).toMatchObject({
      phase: 'exited',
      held: { kind: 'ended', reason: 'idle' },
    });
  });
});

describe('starting a session', () => {
  const program = { kind: 'claude' as const, cwd: CWD, args: ['--settings', '{}'] };
  const tty = { cols: 100, rows: 30, term: 'xterm-256color' };

  it('starts a chat tab’s `claude` in its host, and every other tab as it always did', () => {
    const { client, streams } = fakeClient();
    const target = targetOf(client);
    const held = openTab();
    holdChatHost(held, liveHost({ id: held }), client);
    const shell = openTab('shell');
    const without = openTab();
    const ended = openTab();
    holdChatHost(
      ended,
      liveHost({ id: ended }, { state: { kind: 'ended', endedBy: 'exited' } }),
      client,
    );
    const otherVersion = openTab();
    holdChatHost(otherVersion, liveHost({ id: otherVersion }, { appVersion: '0.9.0' }), client);
    for (const id of [held, shell, without, ended, otherVersion]) {
      show(id);
      connectTerminal(id, target, id === shell ? { kind: 'shell', cwd: CWD } : program);
    }
    expect(streams.map((stream) => stream.kind)).toEqual([
      'held',
      'plain',
      'plain',
      'plain',
      'plain',
    ]);
    const [first, second] = streams;
    expect(first?.slot).toEqual({ id: `host-${held}`, role: 'terminal' });
    expect(first?.params).toEqual({
      instance: 'work',
      program: { claude: { args: ['--settings', '{}'] } },
      cwd: CWD,
      tty,
      env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '1.0.0' },
      origin: 'Claude Manager',
      clipboard: true,
    });
    expect(second?.params).toEqual({
      instance: 'work',
      program: { shell: { argv: null } },
      cwd: CWD,
      tty,
      env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '1.0.0' },
      origin: 'Claude Manager',
      clipboard: true,
    });
  });

  it('leaves a shell’s typing and sizes going straight to its session', () => {
    const { client, streams } = fakeClient();
    const shell = openTab('shell');
    show(shell);
    connectTerminal(shell, targetOf(client), { kind: 'shell', cwd: CWD });
    const stream = lastOf(streams, 'plain');
    terminals.at(-1)?.input('ls\r');
    terminals.at(-1)?.resize(120, 40);
    expect(stream.session.write).toHaveBeenCalledExactlyOnceWith('ls\r');
    expect(stream.session.resize).toHaveBeenCalledExactlyOnceWith(120, 40);
  });

  it('starts over in the same host when reconnected, closing the program it had', () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    holdChatHost(tabId, liveHost({ id: tabId }), client);
    show(tabId);
    connectTerminal(tabId, targetOf(client), program);
    const first = lastOf(streams, 'held');
    first.handlers.onEvent({ ready: {} });
    expect(tabOf(tabId)?.phase).toBe('ready');
    reconnectTerminal(tabId, targetOf(client), program);
    expect(first.session.close).toHaveBeenCalledTimes(1);
    const second = lastOf(streams, 'held');
    expect(second).not.toBe(first);
    expect(second.slot).toEqual({ id: `host-${tabId}`, role: 'terminal' });
    expect(terminalLog).toContain('reset');
    expect(tabOf(tabId)?.phase).toBe('connecting');
  });

  it('ends a held `claude` the way any ends', () => {
    const { client, streams } = fakeClient();
    const tabId = openTab();
    holdChatHost(tabId, liveHost({ id: tabId }), client);
    show(tabId);
    connectTerminal(tabId, targetOf(client), program);
    const stream = lastOf(streams, 'held');
    stream.handlers.onEvent({ ready: {} });
    stream.handlers.onEvent({ exit: { code: 0 } });
    expect(tabOf(tabId)).toMatchObject({ phase: 'exited', exitCode: 0 });
  });
});
