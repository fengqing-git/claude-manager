import { afterEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { TerminalHandlers } from '@/ipc/client';
import type { AttachParams } from '@/ipc/types';
import {
  answerQuestion,
  answerRequest,
  answerWithOption,
  askBridge,
  closeChatBridge,
  detachBridge,
  escapeChat,
  forgetChat,
  resumeArgs,
  showChatPane,
  startChatBridge,
  stopTurn,
  tabFolder,
} from './bridgeSession';
import { useChatStore } from './chatStore';
import { CHAT_PROTOCOL } from './cliSupport';
import { readDraft, setDraftText } from './draft/draftStore';
import { BRIDGE_LOADER, BRIDGE_SOURCE, PLUGIN_FILES } from './guestFiles';
import { EMPTY_ORG_STATUS } from './org/orgStatus';
import { forgetFolderPrefs, readFolderPrefs, rememberFolderPrefs } from './prefs/folderPrefs';
import { rememberSessionEffort, useSessionEffort } from './prefs/sessionEffort';
import { carryLaunchChoice } from './worktree/worktreeLaunch';
import type { WorktreeLaunch } from './worktree/worktreeModel';
import { askWorktree } from './worktree/worktreeRequests';
import { useWorktreeStore } from './worktree/worktreeStore';

const TAB = 'tab-1';
const footer = vi.hoisted(() => ({ text: '' }));

vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  readTerminalTail: () => footer.text,
}));

function harness() {
  let handlers: TerminalHandlers | undefined;
  let params: AttachParams | undefined;
  const written: string[] = [];
  const close = vi.fn();
  const client = {
    attachTerminal(given: AttachParams, taken: TerminalHandlers) {
      params = given;
      handlers = taken;
      return {
        write: (data: string | Uint8Array) => written.push(String(data)),
        pasteImage: async () => {},
        captureClipboardImage: async () => null,
        resize() {},
        ack() {},
        close,
      };
    },
  };
  const say = (message: unknown) =>
    handlers?.onData(new TextEncoder().encode(`${JSON.stringify(message)}\n`));
  return {
    target: { client, instance: 'account' },
    say,
    written,
    close,
    params: () => params,
    event: (event: Parameters<TerminalHandlers['onEvent']>[0]) => handlers?.onEvent(event),
  };
}

const READY = { type: 'ready', pluginDir: '/p', rendezvous: '/r.json', cli: '2.1.325' };
const chat = () => useChatStore.getState().chats[TAB];

afterEach(() => {
  forgetChat(TAB);
  forgetFolderPrefs();
  useSessionEffort.setState({ sessions: {} });
  footer.text = '';
});

describe('startChatBridge', () => {
  it('opens a piped session and keeps the token off the command line', () => {
    const bridge = harness();
    void startChatBridge(TAB, bridge.target, '/work');
    bridge.event({ ready: {} });
    const params = bridge.params();
    expect(params?.tty).toBeNull();
    // The command line holds only the loader; the program is the first line it reads.
    expect(params?.program).toEqual({ shell: { argv: ['python3', '-I', '-c', BRIDGE_LOADER] } });
    expect(JSON.parse(bridge.written[0] ?? '')).toBe(BRIDGE_SOURCE);
    const init = JSON.parse(bridge.written[1] ?? '');
    expect(init.token).toMatch(/^[0-9a-f]{64}$/);
    expect(JSON.stringify(params)).not.toContain(init.token);
  });

  it('hands the bridge the plugin only once its session is open, and only once', () => {
    // The daemon keeps no more than 64 KiB of what is written before a session opens.
    const bridge = harness();
    void startChatBridge(TAB, bridge.target, '/work');
    expect(bridge.written).toEqual([]);
    bridge.event({ ready: {} });
    bridge.event({ ready: {} });
    const inits = bridge.written.map((line) => JSON.parse(line)).filter((m) => m.type === 'init');
    expect(inits).toHaveLength(1);
    expect(inits[0]?.files).toEqual(PLUGIN_FILES);
  });

  it('still falls back to the terminal when the session never opens', async () => {
    vi.useFakeTimers();
    try {
      const bridge = harness();
      const args = startChatBridge(TAB, bridge.target, '/work');
      await vi.advanceTimersByTimeAsync(180_000);
      await expect(args).resolves.toEqual([]);
      expect(bridge.written).toEqual([]);
      expect(chat()).toMatchObject({ phase: 'unavailable', reason: 'bridge_failed' });
    } finally {
      vi.useRealTimers();
    }
  });

  it('gives claude the plugin once the bridge is ready, and shows chat only after hello', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await expect(args).resolves.toEqual([
      '--plugin-dir',
      '/p',
      '--settings',
      JSON.stringify({ env: { CM_RENDEZVOUS: '/r.json' } }),
      '--effort',
      'xhigh',
    ]);
    expect(chat()).toMatchObject({ phase: 'waiting', pane: 'terminal' });
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    expect(chat()).toMatchObject({ phase: 'active', pane: 'chat', cli: '2.1.325' });
  });

  it('starts claude without the plugin directory when the organization seats the plugin', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say({ ...READY, pluginDir: null });
    await expect(args).resolves.toEqual([
      '--settings',
      JSON.stringify({ env: { CM_RENDEZVOUS: '/r.json' } }),
      '--effort',
      'xhigh',
    ]);
    expect(chat()).toMatchObject({ phase: 'waiting', pane: 'terminal' });
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    expect(chat()).toMatchObject({ phase: 'active', pane: 'chat' });
  });

  it('keeps the mode and the session to take up when it leaves the plugin directory out', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', 'session-1', 'bypass');
    bridge.say({ ...READY, pluginDir: null });
    await expect(args).resolves.toEqual([
      '--settings',
      JSON.stringify({
        skipDangerousModePermissionPrompt: true,
        env: { CM_RENDEZVOUS: '/r.json' },
      }),
      '--effort',
      'xhigh',
      '--dangerously-skip-permissions',
      '--resume',
      'session-1',
    ]);
  });

  it('goes on waiting past a ready line that says nothing of the plugin directory', () => {
    const bridge = harness();
    void startChatBridge(TAB, bridge.target, '/work');
    bridge.say({ type: 'ready', rendezvous: '/r.json', cli: '2.1.325' });
    bridge.say({ ...READY, pluginDir: 7 });
    expect(chat()).toMatchObject({ phase: 'starting', pane: 'terminal' });
    expect(bridge.close).not.toHaveBeenCalled();
  });

  it('starts claude in full access only with the CLI’s own flag, and its warning answered here', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', 'session-1', 'bypass');
    expect(chat()?.mode).toBe('bypass');
    bridge.say(READY);
    await expect(args).resolves.toEqual([
      '--plugin-dir',
      '/p',
      '--settings',
      JSON.stringify({
        skipDangerousModePermissionPrompt: true,
        env: { CM_RENDEZVOUS: '/r.json' },
      }),
      '--effort',
      'xhigh',
      '--dangerously-skip-permissions',
      '--resume',
      'session-1',
    ]);
  });

  it('leaves full access out of a plain terminal when the bridge fails', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', 'session-1', 'bypass');
    bridge.say({ type: 'failed' });
    await expect(args).resolves.toEqual(['--resume', 'session-1']);
  });

  it.each([
    ['an unsupported CLI', { ...READY, cli: '2.1.200' }, 'cli_unsupported'],
    ['no CLI yet', { ...READY, cli: null }, 'cli_unsupported'],
    ['a bridge that failed', { type: 'failed', reason: 'boom' }, 'bridge_failed'],
  ])('starts plain and falls back with %s', async (_name, message, reason) => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(message);
    await expect(args).resolves.toEqual([]);
    expect(chat()).toMatchObject({ phase: 'unavailable', reason, pane: 'terminal' });
    expect(bridge.close).toHaveBeenCalled();
  });

  it('starts plain when the session cannot open', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.event({ exit: { code: 127 } });
    await expect(args).resolves.toEqual([]);
    expect(chat()?.reason).toBe('bridge_failed');
  });

  it('falls back when hello names another protocol', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 99, cli: '2.1.325' });
    expect(chat()).toMatchObject({ phase: 'unavailable', reason: 'plugin_mismatch' });
  });

  it('goes back to the terminal when the bridge ends under an active chat', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    bridge.event({ exit: { code: 1 } });
    expect(chat()).toMatchObject({
      phase: 'unavailable',
      reason: 'bridge_ended',
      pane: 'terminal',
    });
  });
});

describe('commands', () => {
  async function active() {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    bridge.written.length = 0;
    return bridge;
  }

  it('answers a permission by its bridge id', async () => {
    const bridge = await active();
    bridge.say({ type: 'permission', id: '7', tool: 'Bash', input: { command: 'ls' } });
    answerRequest(TAB, 'request-7', 'deny');
    expect(JSON.parse(bridge.written[0] ?? '')).toEqual({
      type: 'answer',
      id: '7',
      decision: 'deny',
    });
    expect(chat()?.items[0]).toMatchObject({ state: 'denied' });
  });

  it('carries the reason for a no, and only then', async () => {
    const bridge = await active();
    bridge.say({ type: 'permission', id: '8', tool: 'Bash', input: { command: 'ls' } });
    answerRequest(TAB, 'request-8', 'deny', 'not now');
    expect(JSON.parse(bridge.written[0] ?? '')).toEqual({
      type: 'answer',
      id: '8',
      decision: 'deny',
      message: 'not now',
    });
  });

  it('starts a new tab at Extra on its command line, whatever the account’s own default', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    const launched = await args;
    expect(launched.slice(-2)).toEqual(['--effort', 'xhigh']);
    // The plugin reads the saved default; the session took what its command line said.
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325', model: 'opus', effort: 'high' });
    expect(chat()?.effort).toBe('xhigh');
    const commands = bridge.written.map((line) => JSON.parse(line));
    expect(commands.some((command) => /_effort$/.test(command.type))).toBe(false);
  });

  it('follows the effort the CLI says it set, typed in the terminal or not', async () => {
    const bridge = await active();
    bridge.say({
      type: 'event',
      event: { kind: 'effort', requestId: null, level: 'medium', text: '' },
    });
    expect(chat()?.effort).toBe('medium');
    // `auto` leaves the level to the model, until a request says which.
    bridge.say({
      type: 'event',
      event: { kind: 'effort', requestId: null, level: 'auto', text: '' },
    });
    expect(chat()?.effort).toBeNull();
    bridge.say({
      type: 'event',
      event: { kind: 'step', model: 'claude-opus-5-5', effort: 'high' },
    });
    expect(chat()?.effort).toBe('high');
  });

  it('tells the bridge which pane is showing', async () => {
    const bridge = await active();
    showChatPane(TAB, 'terminal');
    expect(JSON.parse(bridge.written[0] ?? '')).toEqual({ type: 'view', view: 'terminal' });
    expect(chat()?.pane).toBe('terminal');
  });
});

describe('resuming and history', () => {
  const ID = '11111111-2222-4333-8444-555555555555';
  const sent = (written: string[]) => written.map((line) => JSON.parse(line).type);

  it('takes the session up with its own flag, after the plugin arguments', async () => {
    const { target, say } = harness();
    const args = startChatBridge(TAB, target, '/work', ID);
    say(READY);
    expect((await args).slice(-2)).toEqual(['--resume', ID]);
    expect((await args)[0]).toBe('--plugin-dir');
  });

  it('forks a session into a new one when asked, keeping the original as it was', async () => {
    const { target, say, written } = harness();
    const args = startChatBridge(TAB, target, '/work', ID, undefined, undefined, true);
    say(READY);
    expect((await args).slice(-3)).toEqual(['--resume', ID, '--fork-session']);
    // The new conversation starts from the old one's past, so that is what the tab shows.
    const request = written.map((line) => JSON.parse(line)).find((m) => m.type === 'read_session');
    expect(request.id).toBe(ID);
  });

  it('forks in the plain terminal too when the bridge fails', async () => {
    const { target, say } = harness();
    const args = startChatBridge(TAB, target, '/work', ID, undefined, undefined, true);
    say({ type: 'failed', reason: 'x' });
    expect(await args).toEqual(['--resume', ID, '--fork-session']);
  });

  it('never forks without a session to fork', () => {
    expect(resumeArgs(undefined, true)).toEqual([]);
    expect(resumeArgs(ID)).toEqual(['--resume', ID]);
  });

  it('starts a new conversation under the id the tab holds for it, unless it takes one up', () => {
    expect(resumeArgs(undefined, false, ID)).toEqual(['--session-id', ID]);
    expect(resumeArgs('other', false, ID)).toEqual(['--resume', 'other']);
  });

  it('names the new conversation to the bridge, and starts it under that id', async () => {
    const { target, say, written, event } = harness();
    const args = startChatBridge(TAB, target, '/work', undefined, undefined, undefined, false, ID);
    event({ ready: {} });
    expect(JSON.parse(written[1] ?? '').claim).toBe(ID);
    say(READY);
    expect((await args).slice(-2)).toEqual(['--session-id', ID]);
    expect(sent(written)).not.toContain('read_session');
  });

  it('takes the conversation up when the bridge finds the CLI already wrote it', async () => {
    const { target, say, written } = harness();
    const worktree = { name: 'fix', base: 'fresh' as const, setsBase: false, isExisting: true };
    const args = startChatBridge(TAB, target, '/work', undefined, undefined, worktree, false, ID);
    say({ ...READY, claimed: true });
    // A resumed session goes back to its worktree by itself.
    expect((await args).slice(-2)).toEqual(['--resume', ID]);
    expect(await args).not.toContain('--worktree');
    expect(sent(written)).toContain('read_session');
  });

  it('starts the new conversation under its id in the plain terminal too', async () => {
    const { target, say } = harness();
    const args = startChatBridge(TAB, target, '/work', undefined, undefined, undefined, false, ID);
    say({ type: 'failed', reason: 'x' });
    expect(await args).toEqual(['--session-id', ID]);
  });

  it('goes on at the effort the session last ran at', async () => {
    rememberSessionEffort(ID, 'max');
    rememberFolderPrefs('account', '/work', { effort: 'low' });
    const { target, say } = harness();
    const args = startChatBridge(TAB, target, '/work', ID);
    say(READY);
    expect(await args).toEqual(expect.arrayContaining(['--effort', 'max']));
  });

  it('still resumes in the plain terminal when the bridge fails', async () => {
    const { target, say } = harness();
    const args = startChatBridge(TAB, target, '/work', ID);
    say({ type: 'failed', reason: 'x' });
    expect(await args).toEqual(['--resume', ID]);
  });

  it('adds nothing for a new session', async () => {
    const { target, say } = harness();
    const args = startChatBridge(TAB, target, '/work');
    say(READY);
    expect(await args).not.toContain('--resume');
    expect(chat()?.isLoadingHistory).toBe(false);
  });

  it('reads the past of a resumed session as soon as the bridge is up', () => {
    const { target, say, written } = harness();
    startChatBridge(TAB, target, '/work', ID);
    say(READY);
    expect(chat()?.isLoadingHistory).toBe(true);
    const request = written.map((line) => JSON.parse(line)).find((m) => m.type === 'read_session');
    expect(request.id).toBe(ID);
    say({
      type: 'history_chunk',
      requestId: request.requestId,
      items: [{ k: 'text', text: 'old' }],
    });
    say({ type: 'history_end', requestId: request.requestId, chunks: 1 });
    expect(chat()?.items).toEqual([{ kind: 'assistant', id: 'history-0', text: 'old' }]);
    expect(chat()?.isLoadingHistory).toBe(false);
  });

  it('notes the session and asks for the list when the plugin says hello', () => {
    const { target, say, written } = harness();
    startChatBridge(TAB, target, '/work');
    say(READY);
    say({ type: 'hello', protocol: CHAT_PROTOCOL, cli: '2.1.325', session: ID });
    expect(chat()?.sessionId).toBe(ID);
    expect(sent(written)).toContain('list_sessions');
  });

  it('refuses a session id that is not one', () => {
    const { target, say } = harness();
    startChatBridge(TAB, target, '/work');
    say(READY);
    say({ type: 'hello', protocol: CHAT_PROTOCOL, cli: '2.1.325', session: '--x' });
    expect(chat()?.sessionId).toBeNull();
  });
});

describe('what the session says of its organization', () => {
  afterEach(() => {
    for (const tabId of Object.keys(useChatStore.getState().chats)) forgetChat(tabId);
    useTerminalStore.getState().closeAll();
    useChatStore.setState({ orgBySlot: {} });
  });

  const HELLO = { type: 'hello', protocol: 2, cli: '2.1.325' };
  const WAITING = {
    type: 'event',
    event: { kind: 'attention', reason: 'question', message: 'Which database?', skipped: true },
  };

  it('is noted as the bridge reports, and then the plugin', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say({ ...READY, marketplace: 'repaired' });
    await args;
    expect(chat()?.org).toEqual({
      ...EMPTY_ORG_STATUS,
      marketplace: 'repaired',
      usesPluginDir: true,
    });
    bridge.say({ ...HELLO, plugin: '0.1.3', tier: 'user', managed: true });
    expect(chat()?.org).toEqual({
      pluginVersion: '0.1.3',
      tier: 'user',
      isManaged: true,
      marketplace: 'repaired',
      usesPluginDir: true,
      hasSkippedPrompt: false,
    });
  });

  it('says when claude started without the plugin directory', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say({ ...READY, pluginDir: null, marketplace: 'current' });
    await args;
    bridge.say({ ...HELLO, plugin: '0.1.3', tier: 'prepend', managed: true });
    expect(chat()?.org).toMatchObject({
      tier: 'prepend',
      marketplace: 'current',
      usesPluginDir: false,
    });
  });

  it('follows a plugin that says hello again, though the tab is already in chat', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ ...HELLO, plugin: '0.1.3', tier: 'user', managed: null });
    bridge.say(WAITING);
    bridge.say({ ...HELLO, plugin: '0.1.3', tier: 'user', managed: true });
    expect(chat()?.org).toMatchObject({ tier: 'user', isManaged: true, hasSkippedPrompt: true });
  });

  it('learns nothing from a bridge whose claude starts as a plain terminal', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say({ ...READY, cli: '2.1.200', marketplace: 'installed' });
    await args;
    expect(chat()).toMatchObject({ phase: 'unavailable', org: EMPTY_ORG_STATUS });
  });

  it('learns nothing from the hello of a plugin it cannot talk to', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say({ ...READY, marketplace: 'installed' });
    await args;
    bridge.say({ ...HELLO, protocol: 99, plugin: '9.9.9', tier: 'prepend', managed: true });
    expect(chat()?.org).toEqual({ ...EMPTY_ORG_STATUS, marketplace: 'installed' });
  });

  it('is kept for the tab’s account, past the tab itself', async () => {
    const tab = useTerminalStore.getState().openTab(2, 'claude', '/work', { chat: true });
    const bridge = harness();
    const args = startChatBridge(tab, bridge.target, '/work');
    bridge.say({ ...READY, marketplace: 'current' });
    await args;
    bridge.say({ ...HELLO, plugin: '0.1.3', tier: 'user', managed: true });
    const known = useChatStore.getState().orgBySlot[2];
    expect(known).toMatchObject({ pluginVersion: '0.1.3', tier: 'user', marketplace: 'current' });
    forgetChat(tab);
    expect(useChatStore.getState().orgBySlot[2]).toBe(known);
  });
});

describe('prompts the view was not given, and answers overruled beneath it', () => {
  async function active() {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    bridge.written.length = 0;
    return bridge;
  }
  const attention = (reason: string, message = '') => ({
    type: 'event',
    event: { kind: 'attention', reason, message, skipped: false },
  });
  const settled = (id: string, outcome: string, reason: string) => ({
    type: 'event',
    event: { kind: 'permission_settled', id, outcome, reason },
  });

  it('says what waits in the terminal until the person goes there', async () => {
    const bridge = await active();
    bridge.say(attention('permission', 'Claude needs your permission to use Bash'));
    expect(chat()?.attention).toEqual({
      reason: 'permission',
      message: 'Claude needs your permission to use Bash',
    });
    showChatPane(TAB, 'terminal');
    expect(chat()).toMatchObject({ pane: 'terminal', attention: null });
    expect(JSON.parse(bridge.written[0] ?? '')).toEqual({ type: 'view', view: 'terminal' });
  });

  it('keeps it while the person stays in the chat', async () => {
    const bridge = await active();
    bridge.say(attention('plan'));
    showChatPane(TAB, 'chat');
    expect(chat()).toMatchObject({ pane: 'chat', attention: { reason: 'plan', message: '' } });
  });

  it('drops it once the session moves on', async () => {
    const bridge = await active();
    bridge.say(attention('question'));
    bridge.say({ type: 'event', event: { kind: 'tool_end', id: 'ask', text: 'Postgres' } });
    expect(chat()?.attention).toBeNull();
  });

  it('drops it with the tab’s session, and leaves the conversation as it was', async () => {
    const bridge = await active();
    bridge.say({
      type: 'event',
      event: { kind: 'user', text: 'hi', origin: 'composer', images: 0 },
    });
    bridge.say(attention('elicitation'));
    closeChatBridge(TAB);
    expect(chat()?.attention).toBeNull();
    expect(chat()).toMatchObject({ phase: 'active', items: [{ kind: 'user', text: 'hi' }] });
  });

  it('ignores a prompt that waits for a reason it does not know', async () => {
    const bridge = await active();
    bridge.say(attention('idle'));
    expect(chat()?.attention).toBeNull();
  });

  it('shows on an allowed request that the hooks beneath refused it', async () => {
    const bridge = await active();
    bridge.say({ type: 'permission', id: '7', tool: 'Bash', input: { command: 'rm -rf /' } });
    answerRequest(TAB, 'request-7', 'allow');
    bridge.say(settled('7', 'denied', 'Refused by policy.'));
    expect(chat()?.items[0]).toMatchObject({
      id: 'request-7',
      state: 'allowed',
      settled: { outcome: 'denied', reason: 'Refused by policy.' },
    });
  });

  it('shows on an answered question that Claude Code asks it again in the terminal', async () => {
    const bridge = await active();
    bridge.say({ type: 'permission', id: '8', kind: 'question', tool: 'AskUserQuestion' });
    answerQuestion(TAB, 'request-8', { 'Which database?': 'Postgres' });
    bridge.say(settled('8', 'ask', 'Confirm in the terminal.'));
    expect(chat()?.items[0]).toMatchObject({
      request: 'question',
      state: 'allowed',
      summary: 'Postgres',
      settled: { outcome: 'ask', reason: 'Confirm in the terminal.' },
    });
  });

  it('leaves a refusal made here as the last word', async () => {
    const bridge = await active();
    bridge.say({ type: 'permission', id: '9', tool: 'Bash', input: {} });
    answerRequest(TAB, 'request-9', 'deny');
    bridge.say(settled('9', 'denied', 'Refused by policy.'));
    expect(chat()?.items[0]).toMatchObject({ state: 'denied' });
    expect(chat()?.items[0]).not.toHaveProperty('settled');
  });
});

describe('starting in a worktree', () => {
  const launch = (over: Partial<WorktreeLaunch> = {}): WorktreeLaunch => ({
    name: 'fix-login',
    base: 'fresh',
    setsBase: false,
    isExisting: false,
    ...over,
  });
  const SETTINGS = JSON.stringify({ env: { CM_RENDEZVOUS: '/r.json' } });

  it('puts the flag and the name last, after the mode', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', undefined, 'plan', launch());
    bridge.say(READY);
    await expect(args).resolves.toEqual([
      '--plugin-dir',
      '/p',
      '--settings',
      SETTINGS,
      '--effort',
      'xhigh',
      '--permission-mode',
      'plan',
      '--worktree',
      'fix-login',
    ]);
  });

  it('ends with the bare flag when the CLI is to pick the name', async () => {
    const bridge = harness();
    const args = startChatBridge(
      TAB,
      bridge.target,
      '/work',
      undefined,
      'default',
      launch({ name: null }),
    );
    bridge.say(READY);
    expect((await args).slice(-3)).toEqual(['--permission-mode', 'default', '--worktree']);
  });

  it('comes after the session to resume, too', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', 'session-1', undefined, launch());
    bridge.say(READY);
    expect((await args).slice(-4)).toEqual(['--resume', 'session-1', '--worktree', 'fix-login']);
  });

  it('passes the base in the launch’s own settings, and only when the launch sets it', async () => {
    const bridge = harness();
    const worktree = launch({ base: 'head', setsBase: true });
    const args = startChatBridge(TAB, bridge.target, '/work', undefined, 'bypass', worktree);
    bridge.say(READY);
    expect((await args)[3]).toBe(
      JSON.stringify({
        skipDangerousModePermissionPrompt: true,
        worktree: { baseRef: 'head' },
        env: { CM_RENDEZVOUS: '/r.json' },
      }),
    );
    forgetChat(TAB);
    const plain = harness();
    const unset = startChatBridge(
      TAB,
      plain.target,
      '/work',
      undefined,
      undefined,
      launch({ base: 'head' }),
    );
    plain.say(READY);
    expect((await unset)[3]).toBe(SETTINGS);
  });

  it('still starts in the worktree when the bridge fails and the tab is a plain terminal', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', 'session-1', 'plan', launch());
    bridge.say({ type: 'failed' });
    await expect(args).resolves.toEqual(['--resume', 'session-1', '--worktree', 'fix-login']);
    forgetChat(TAB);
    const named = harness();
    const unnamed = startChatBridge(
      TAB,
      named.target,
      '/work',
      undefined,
      undefined,
      launch({ name: null }),
    );
    named.event({ exit: { code: 127 } });
    await expect(unnamed).resolves.toEqual(['--worktree']);
  });

  it('adds nothing for a tab that starts in its folder', async () => {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work', undefined, 'plan');
    bridge.say(READY);
    expect(await args).not.toContain('--worktree');
  });
});

describe('questions about the repository', () => {
  const sentTypes = (bridge: ReturnType<typeof harness>) =>
    bridge.written.map((line) => JSON.parse(line).type as string);
  const idOf = (bridge: ReturnType<typeof harness>, type: string) =>
    bridge.written.map((line) => JSON.parse(line)).find((command) => command.type === type)
      ?.requestId as string;
  const REMOVED = { type: 'worktree_removed', ok: true, reason: '', isBranchDeleted: true };

  async function active() {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325', baseRef: 'head' });
    return bridge;
  }

  it('begin at hello, which also says where the session starts a worktree from', async () => {
    const bridge = await active();
    expect(sentTypes(bridge).slice(-2)).toEqual(['repo_info', 'list_worktrees']);
    expect(chat()?.baseRef).toBe('head');
    expect(useWorktreeStore.getState().tabs[TAB]).toMatchObject({
      base: 'head',
      repoState: 'loading',
    });
  });

  it('resolve to the bridge’s answer, and to nothing without a bridge', async () => {
    const bridge = await active();
    bridge.say({ type: 'worktree_failed', requestId: idOf(bridge, 'repo_info') });
    const answer = askBridge(TAB, { type: 'worktree_status', path: '/work/x', detail: false });
    bridge.say({
      type: 'worktree_status',
      requestId: idOf(bridge, 'worktree_status'),
      path: '/work/x',
      worktree: null,
    });
    await expect(answer).resolves.toMatchObject({ path: '/work/x', worktree: null });
    await expect(askBridge('tab-nowhere', { type: 'repo_info' })).resolves.toBeNull();
  });

  it('get no answer once the tab’s session has ended, and the tab’s state goes with the tab', async () => {
    const bridge = await active();
    const answer = askBridge(TAB, { type: 'worktree_ignore' });
    closeChatBridge(TAB);
    await expect(answer).resolves.toBeNull();
    expect(bridge.close).toHaveBeenCalled();
    expect(useWorktreeStore.getState().tabs[TAB]).toBeDefined();
    forgetChat(TAB);
    expect(useWorktreeStore.getState().tabs[TAB]).toBeUndefined();
  });

  it('keep a bridge open until the removal it is running has answered', async () => {
    const bridge = await active();
    bridge.say({ type: 'worktree_failed', requestId: idOf(bridge, 'repo_info') });
    const removal = askBridge(TAB, {
      type: 'worktree_remove',
      path: '/work/x',
      force: false,
      wait: false,
    });
    closeChatBridge(TAB);
    expect(bridge.close).not.toHaveBeenCalled();
    bridge.say({ ...REMOVED, requestId: idOf(bridge, 'worktree_remove') });
    await expect(removal).resolves.toMatchObject({ ok: true });
    await Promise.resolve();
    expect(bridge.close).toHaveBeenCalledTimes(1);
  });

  it('hands the bridge over without closing it, for a removal after the tab is gone', async () => {
    const bridge = await active();
    bridge.say({ type: 'worktree_failed', requestId: idOf(bridge, 'repo_info') });
    bridge.say({ type: 'worktree_failed', requestId: idOf(bridge, 'list_worktrees') });
    const detached = detachBridge(TAB);
    expect(detached).not.toBeNull();
    expect(detachBridge(TAB)).toBeNull();
    forgetChat(TAB);
    expect(bridge.close).not.toHaveBeenCalled();
    if (!detached) return;
    const removal = askWorktree(detached, {
      type: 'worktree_remove',
      path: '/work/x',
      force: true,
      wait: true,
    });
    expect(JSON.parse(bridge.written.at(-1) ?? '{}')).toMatchObject({
      type: 'worktree_remove',
      path: '/work/x',
      force: true,
      wait: true,
    });
    // A detached bridge has nothing else to say to the tab, which may be open again by now.
    void startChatBridge(TAB, harness().target, '/work');
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    expect(chat()?.phase).toBe('starting');
    bridge.say({ ...REMOVED, requestId: idOf(bridge, 'worktree_remove') });
    await expect(removal).resolves.toMatchObject({ ok: true, isBranchDeleted: true });
    detached.close();
    detached.close();
    expect(bridge.close).toHaveBeenCalledTimes(1);
  });

  it('give up on a detached bridge whose session ends before it answered', async () => {
    const bridge = await active();
    const detached = detachBridge(TAB);
    if (!detached) throw new Error('no bridge');
    const removal = askWorktree(detached, {
      type: 'worktree_remove',
      path: '/work/x',
      force: true,
      wait: true,
    });
    bridge.event({ exit: { code: 0 } });
    await expect(removal).resolves.toBeNull();
    expect(bridge.close).toHaveBeenCalledTimes(1);
    expect(chat()?.phase).toBe('active');
  });

  it('take an answer only from the tab’s own bridge', async () => {
    const bridge = await active();
    const other = harness();
    void startChatBridge('tab-2', other.target, '/work');
    other.say(READY);
    const requestId = idOf(bridge, 'repo_info');
    other.say({ type: 'repo_info', requestId, state: 'no_git' });
    expect(useWorktreeStore.getState().tabs[TAB]?.repo).toBeNull();
    bridge.say({ type: 'repo_info', requestId, state: 'not_repository' });
    await Promise.resolve();
    expect(useWorktreeStore.getState().tabs[TAB]?.repo?.state).toBe('not_repository');
    forgetChat('tab-2');
  });
});

describe('what a folder remembers', () => {
  async function open(instance = 'account', cwd = '/work', mode?: 'plan', resume?: string) {
    const bridge = harness();
    const args = startChatBridge(TAB, { ...bridge.target, instance }, cwd, resume, mode);
    bridge.say(READY);
    const launched = await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    const commands = bridge.written.map((line) => JSON.parse(line));
    return { bridge, launched, commands };
  }

  it('knows the tab’s account and folder', async () => {
    await open();
    expect(tabFolder(TAB)).toEqual({ instance: 'account', cwd: '/work' });
  });

  it('starts the next tab there at its effort and mode, on the command line', async () => {
    rememberFolderPrefs('account', '/work', {
      // An older version kept a model too: `/model` now keeps the CLI's own default instead.
      model: 'claude-sonnet-5',
      effort: 'high',
      mode: 'acceptEdits',
    });
    const { launched, commands } = await open();
    // On the command line they are the session's alone: the saved defaults stay.
    expect(launched).not.toContain('--model');
    expect(launched.slice(-4)).toEqual(['--effort', 'high', '--permission-mode', 'acceptEdits']);
    expect(chat()?.mode).toBe('acceptEdits');
    expect(commands.some((command) => /^(set|switch)_(model|effort)$/.test(command.type))).toBe(
      false,
    );
    expect(chat()).toMatchObject({
      switchingModel: null,
      switchingEffort: null,
      effort: 'high',
      pickedModel: null,
    });
  });

  it('starts a tab on the model the tab it came from named, as spelled there, and on no other', async () => {
    const from = 'tab-from';
    useChatStore.getState().begin(from);
    useChatStore.getState().setPickedModel(from, 'opus[1m]');
    carryLaunchChoice(from, TAB);
    const { launched } = await open();
    expect(launched).toEqual(expect.arrayContaining(['--model', 'opus[1m]']));
    expect(chat()?.pickedModel).toBe('opus[1m]');
    forgetChat(TAB);

    useChatStore.getState().setPickedModel(from, '--dangerously-skip-permissions');
    carryLaunchChoice(from, TAB);
    const refused = await open();
    expect(refused.launched).not.toContain('--model');
    expect(refused.launched).not.toContain('--dangerously-skip-permissions');
    expect(chat()?.pickedModel).toBeNull();
    forgetChat(from);
  });

  it('leaves a resumed conversation on the model it ran on, which the CLI restores', async () => {
    rememberFolderPrefs('account', '/work', { model: 'claude-sonnet-5' });
    const { launched } = await open('account', '/work', undefined, 'session-1');
    expect(launched).not.toContain('--model');
    expect(launched.slice(-2)).toEqual(['--resume', 'session-1']);
  });

  it('starts no claude on a model name it would read as more, nor an effort it does not know', async () => {
    rememberFolderPrefs('account', '/work', {
      model: '--dangerously-skip-permissions',
      effort: '--dangerously-skip-permissions',
    });
    const { launched } = await open();
    expect(launched).not.toContain('--model');
    expect(launched).not.toContain('--dangerously-skip-permissions');
    expect(launched.slice(-2)).toEqual(['--effort', 'xhigh']);
  });

  it('starts a resumed conversation at the folder’s effort too', async () => {
    rememberFolderPrefs('account', '/work', { effort: 'low' });
    const { launched } = await open('account', '/work', undefined, 'session-1');
    expect(launched).toEqual(expect.arrayContaining(['--effort', 'low']));
  });

  it('leaves a mode the caller gives, and another account’s folder, as they are', async () => {
    rememberFolderPrefs('account', '/work', { mode: 'auto', effort: 'low' });
    const given = await open('account', '/work', 'plan');
    expect(given.launched.slice(-2)).toEqual(['--permission-mode', 'plan']);
    forgetChat(TAB);
    const other = await open('second-account');
    expect(other.launched.join(' ')).not.toContain('--permission-mode');
    expect(other.launched.slice(-2)).toEqual(['--effort', 'xhigh']);
    expect(other.launched).not.toContain('--model');
  });

  it('does not keep what the app chose by itself', async () => {
    await open();
    expect(chat()?.effort).toBe('xhigh');
    expect(readFolderPrefs('account', '/work')).toEqual({ model: null, effort: null, mode: null });
  });
});

describe('the draft', () => {
  it('outlives a fresh start of the tab’s session, and goes with the tab', async () => {
    const bridge = harness();
    void startChatBridge(TAB, bridge.target, '/work');
    setDraftText(TAB, 'half written');
    closeChatBridge(TAB);
    void startChatBridge(TAB, harness().target, '/work');
    expect(readDraft(TAB).text).toBe('half written');
    forgetChat(TAB);
    expect(readDraft(TAB).text).toBe('');
  });
});

describe('Esc in the chat view', () => {
  async function active() {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    bridge.written.length = 0;
    return {
      ...bridge,
      commands: () => bridge.written.map((line) => JSON.parse(line)),
      event: (event: object) => bridge.say({ type: 'event', event }),
    };
  }

  it('refuses the first waiting card when it asks for permission, without a note', async () => {
    const bridge = await active();
    bridge.event({ kind: 'turn_start', turn: 't1' });
    bridge.say({ type: 'permission', id: '7', tool: 'Bash', input: {} });
    bridge.say({ type: 'permission', id: '8', tool: 'Bash', input: {} });
    expect(escapeChat(TAB)).toBe(true);
    expect(bridge.commands()).toEqual([{ type: 'answer', id: '7', decision: 'deny' }]);
    expect(chat()?.items.find((item) => item.id === 'request-8')).toMatchObject({
      state: 'pending',
    });
  });

  it('stops a running turn when the first card is not a permission, or there is none', async () => {
    const bridge = await active();
    bridge.event({ kind: 'turn_start', turn: 't1' });
    bridge.say({ type: 'permission', id: '8', kind: 'question', tool: 'AskUserQuestion' });
    bridge.say({ type: 'permission', id: '9', tool: 'Bash', input: {} });
    expect(escapeChat(TAB)).toBe(true);
    expect(bridge.commands()).toEqual([{ type: 'abort' }]);
  });

  it('does nothing while idle, or while the terminal shows', async () => {
    const bridge = await active();
    expect(escapeChat(TAB)).toBe(false);
    bridge.event({ kind: 'turn_start', turn: 't1' });
    showChatPane(TAB, 'terminal');
    bridge.written.length = 0;
    expect(escapeChat(TAB)).toBe(false);
    expect(escapeChat('no-such-tab')).toBe(false);
    expect(bridge.commands()).toEqual([]);
    stopTurn(TAB);
  });
});

describe('remembering a permission', () => {
  const RULES = {
    type: 'addRules',
    rules: [{ toolName: 'Bash', ruleContent: 'npm test' }],
    behavior: 'allow',
    destination: 'localSettings',
  };

  async function asked(suggestions: unknown[]) {
    const bridge = harness();
    const args = startChatBridge(TAB, bridge.target, '/work');
    bridge.say(READY);
    await args;
    bridge.say({ type: 'hello', protocol: 2, cli: '2.1.325' });
    bridge.say({
      type: 'permission',
      id: '7',
      tool: 'Bash',
      input: { command: 'npm test' },
      canRemember: true,
      suggestions,
    });
    bridge.written.length = 0;
    return bridge;
  }

  it('keeps the CLI’s suggestions on the request, a bad one null where it stood', async () => {
    await asked([{ type: 'nonsense' }, RULES]);
    expect(chat()?.items[0]).toMatchObject({ kind: 'request', suggestions: [null, RULES] });
  });

  it('allows with the chosen suggestion by index, and leaves its label', async () => {
    const bridge = await asked([RULES]);
    const option = {
      index: 0,
      kind: 'rule' as const,
      scope: 'local' as const,
      subjects: ['Bash(npm test)'],
      file: '.claude/settings.local.json',
    };
    answerWithOption(TAB, 'request-7', option, 'Always allow Bash(npm test) in this project');
    // The label goes too: the bridge says it back with `answered`, so a replay shows it.
    expect(bridge.written.map((line) => JSON.parse(line))).toEqual([
      {
        type: 'answer',
        id: '7',
        decision: 'allow',
        suggestion: 0,
        label: 'Always allow Bash(npm test) in this project',
      },
    ]);
    expect(chat()?.items[0]).toMatchObject({
      state: 'allowed',
      summary: 'Always allow Bash(npm test) in this project',
    });
  });

  it('names no suggestion past the eight the wire carries', async () => {
    const bridge = await asked([RULES]);
    const option = {
      index: 8,
      kind: 'rule' as const,
      scope: 'session' as const,
      subjects: [],
      file: null,
    };
    answerWithOption(TAB, 'request-7', option, 'x');
    expect(bridge.written).toEqual([]);
    expect(chat()?.items[0]).toMatchObject({ state: 'pending' });
  });

  it('lets the mode menu catch up after an option that switched the mode', async () => {
    // Loaded here first, as the app has long loaded it by the time anyone answers.
    await import('./modeControl');
    vi.useFakeTimers();
    try {
      await asked([{ type: 'setMode', mode: 'acceptEdits', destination: 'session' }]);
      const rule = '─'.repeat(40);
      footer.text = [rule, '❯ ', rule, '  ? for shortcuts'].join('\n');
      const option = {
        index: 0,
        kind: 'mode' as const,
        scope: 'session' as const,
        subjects: ['acceptEdits'],
        file: null,
      };
      answerWithOption(TAB, 'request-7', option, 'Allow and switch to Accept edits');
      await vi.advanceTimersByTimeAsync(300);
      expect(chat()?.mode).toBe('default');
      footer.text = [rule, '❯ ', rule, '  ⏵⏵ accept edits on (shift+tab to cycle)'].join('\n');
      await vi.advanceTimersByTimeAsync(300);
      expect(chat()?.mode).toBe('acceptEdits');
    } finally {
      vi.useRealTimers();
    }
  });
});
