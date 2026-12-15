import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, holdChatHost, releaseChatHost } from '@/features/terminal/chatHosts';
import { resetHostRecords } from '@/features/terminal/hostRecord';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import type { ChatHost } from '@/ipc/types';
import { restartTab, startTab } from '../chatStart';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { runningHostOf, runsConversation } from './daemonJoin';
import { isDaemonTab } from './daemonTabs';
import { FakeChatClient, freshHost, settle } from './daemonTestKit';
import { chatRef, INSTANCE, SESSION } from './fixtures/daemonLog';

const mocks = vi.hoisted(() => ({
  host: null as ChatHost | null,
  prepareChatHost: vi.fn(),
  connectTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
}));

vi.mock('@/features/terminal/hostStart', () => ({
  prepareChatHost: mocks.prepareChatHost,
}));
vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  connectTerminal: mocks.connectTerminal,
  reconnectTerminal: mocks.reconnectTerminal,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: vi.fn(),
}));

const running: ChatHost['terminal'] = {
  state: { kind: 'running' },
  first: 0,
  next: 12,
  size: { cols: 100, rows: 30 },
  hasViewer: false,
};

/** The host the background service made for a phone's conversation, its `claude` running. */
function phoneHost(patch: Partial<ChatHost> = {}): ChatHost {
  return {
    ...freshHost('phone-host', INSTANCE),
    record: { madeFor: 'phone' },
    engine: 'daemon',
    chat: chatRef(),
    terminal: running,
    ...patch,
  };
}

describe('which host runs a conversation', () => {
  it('is a live host of the daemon’s whose runner has it, `claude` running or being rebuilt', () => {
    expect(runsConversation(phoneHost(), SESSION)).toBe(true);
    expect(runsConversation(phoneHost(), SESSION.toUpperCase())).toBe(true);
    expect(runsConversation(phoneHost({ terminal: null }), SESSION)).toBe(true);
    const exited = { ...running, state: { kind: 'exited' as const } } as ChatHost['terminal'];
    expect(runsConversation(phoneHost({ terminal: exited }), SESSION)).toBe(false);
    const rebuilding = {
      state: 'rebuilding' as const,
      cause: 'claudeEnded' as const,
      attempt: 1,
      at: '2026-11-22T00:00:00Z',
    };
    expect(runsConversation(phoneHost({ terminal: exited, recovery: rebuilding }), SESSION)).toBe(
      true,
    );
    expect(runsConversation(phoneHost({ engine: 'app', chat: null }), SESSION)).toBe(false);
    expect(
      runsConversation(phoneHost({ state: { kind: 'ended', endedBy: 'exited' } }), SESSION),
    ).toBe(false);
    expect(runsConversation(phoneHost(), '99999999-2222-4333-8444-555555555555')).toBe(false);
  });

  it('is looked for in the tab’s own account only', async () => {
    const other = phoneHost({ id: 'other', instance: '99999999-0000-4000-8000-000000000000' });
    const fake = new FakeChatClient().answer('chatHost.list', () => [other]);
    expect(await runningHostOf(fake as never, SESSION, INSTANCE)).toBeNull();
    expect(await runningHostOf(fake as never, SESSION)).toMatchObject({ id: 'other' });
    const failing = new FakeChatClient();
    expect(await runningHostOf(failing as never, SESSION, INSTANCE)).toBeNull();
  });
});

describe('opening a conversation the daemon already runs', () => {
  let tabId = '';
  let fake: FakeChatClient;
  const target = () => ({
    client: fake as never,
    instance: INSTANCE,
    appVersion: '0.1.0',
    openLink: vi.fn(),
    copyText: vi.fn(),
    copyFromLinux: vi.fn(),
  });
  const tab = () => {
    const opened = useTerminalStore.getState().tabs[tabId];
    if (!opened) throw new Error('no tab');
    return opened;
  };
  const updates = () =>
    fake.sent('chatHost.update') as { host: string; record: Record<string, unknown> }[];
  const expectNoSecondClaude = () => {
    expect(fake.sent('chat.start')).toEqual([]);
  };

  beforeEach(() => {
    useChatStore.setState({ chats: {}, viewers: {} });
    for (const mock of Object.values(mocks)) if (typeof mock === 'function') mock.mockClear();
    // As the real one, it holds the host it gives the tab.
    mocks.prepareChatHost.mockImplementation(async (id: string) => {
      if (mocks.host) holdChatHost(id, mocks.host, fake as never);
      return mocks.host;
    });
    fake = new FakeChatClient()
      .answer('chat.ask', () => ({ replies: [] }))
      .answer('chatHost.list', () => [phoneHost()])
      .answer('chatHost.update', (params) => ({
        ...phoneHost(),
        record: (params as { record: Record<string, unknown> }).record,
        revision: 2,
      }));
    tabId = useTerminalStore.getState().openTab(7, 'claude', '/work', {
      chat: true,
      resume: SESSION,
    });
    mocks.host = freshHost('h-new', INSTANCE);
  });

  afterEach(() => {
    forgetChat(tabId);
    releaseChatHost(tabId);
    resetHostRecords();
    useTerminalStore.getState().closeAll();
  });

  it('watches the runner’s conversation in its host', async () => {
    await startTab(tab(), target(), { resume: SESSION });
    expectNoSecondClaude();
    expect(mocks.prepareChatHost).not.toHaveBeenCalled();
    expect(fake.watches).toHaveLength(1);
    expect(fake.watch.params.chat).toEqual(chatRef());
    expect(isDaemonTab(tabId)).toBe(true);
    expect(chatHostOf(tabId)?.id).toBe('phone-host');
    expect(mocks.connectTerminal).toHaveBeenCalledWith(tabId, expect.anything(), {
      kind: 'claude',
      cwd: '/work',
    });
    // The tab's record goes into the host, saying the phone started it.
    await settle();
    const [written] = updates();
    expect(written?.host).toBe('phone-host');
    expect(written?.record).toMatchObject({ v: 1, tab: { id: tabId, resume: SESSION } });
    expect(written?.record.origin).toBe('phone');
    expect(written?.record.plugin).toBeUndefined();
  });

  it('says nothing of a phone or a plugin for one a closed tab of the person’s gave back', async () => {
    const given = phoneHost({ record: { v: 1, tab: { id: 'gone', order: 0, title: 'app' } } });
    fake.answer('chatHost.list', () => [given]);
    await startTab(tab(), target(), { resume: SESSION });
    expectNoSecondClaude();
    await settle();
    const [written] = updates();
    expect(written?.record).toMatchObject({ v: 1, tab: { id: tabId, resume: SESSION } });
    expect(written?.record.origin).toBeUndefined();
    expect(written?.record.plugin).toBeUndefined();
  });

  it('remembers the plugin that opened it, by its store id, to give it back on close', async () => {
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    fake.answer('chatHost.list', () => [phoneHost({ record: { madeFor: 'plugin', plugin } })]);
    await startTab(tab(), target(), { resume: SESSION });
    expectNoSecondClaude();
    await settle();
    const [written] = updates();
    expect(written?.record).toMatchObject({ v: 1, origin: 'plugin', plugin });
  });

  it('starts a fork of it as a conversation of its own', async () => {
    fake.answer('chat.start', () => ({ chat: chatRef('44444444-2222-4333-8444-555555555555') }));
    await startTab(tab(), target(), { resume: SESSION, fork: true });
    expect(fake.sent('chat.start')).toHaveLength(1);
    expect(chatHostOf(tabId)?.id).toBe('h-new');
  });

  it('shows the tab of this window that runs it rather than a second one', async () => {
    await startTab(tab(), target(), { resume: SESSION });
    const first = tabId;
    tabId = useTerminalStore.getState().openTab(7, 'claude', '/work', {
      chat: true,
      resume: SESSION,
    });
    await startTab(tab(), target(), { resume: SESSION });
    expect(useTerminalStore.getState().tabs[tabId]).toBeUndefined();
    expect(useTerminalStore.getState().active[7]).toBe(first);
    expect(fake.watches).toHaveLength(1);
    forgetChat(first);
    releaseChatHost(first);
  });

  it('joins the `claude` that runs it already when the daemon says so at the start', async () => {
    // The daemon's list did not have it yet; its `chat.start` says it runs it.
    let lists = 0;
    fake
      .answer('chatHost.list', () => (lists++ === 0 ? [] : [phoneHost()]))
      .answer('chat.start', () => {
        throw new DaemonError({
          code: 'conversation_in_use',
          message: 'runs',
          params: { place: 'daemon' },
        });
      });
    await startTab(tab(), target(), { resume: SESSION });
    expect(chatHostOf(tabId)?.id).toBe('phone-host');
    expect(fake.sent('chatHost.end')).toEqual([{ host: 'h-new' }]);
    expect(isDaemonTab(tabId)).toBe(true);
  });

  it('says so when another `claude` runs it, and starts nothing', async () => {
    fake
      .answer('chatHost.list', () => [])
      .answer('chat.start', () => {
        throw new DaemonError({
          code: 'conversation_in_use',
          message: 'runs',
          params: { place: 'app' },
        });
      });
    await startTab(tab(), target(), { resume: SESSION });
    expect(mocks.connectTerminal).not.toHaveBeenCalled();
    expect(tab()).toMatchObject({ phase: 'failed', error: { code: 'conversation_in_use' } });
    // Trying again once the daemon runs it joins it.
    fake.answer('chatHost.list', () => [phoneHost()]);
    mocks.host = freshHost('h-new', INSTANCE);
    useTerminalStore.getState().updateTab(tabId, { phase: 'connecting', error: null });
    await restartTab(tab(), target(), { kind: 'claude', cwd: '/work' });
    expect(fake.sent('chat.start')).toHaveLength(1);
    expect(fake.sent('chatHost.end')).toEqual([{ host: 'h-new' }]);
    expect(chatHostOf(tabId)?.id).toBe('phone-host');
    expect(mocks.reconnectTerminal).toHaveBeenCalledTimes(1);
  });
});
