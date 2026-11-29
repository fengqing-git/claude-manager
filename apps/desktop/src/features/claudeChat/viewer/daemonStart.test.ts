import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatHostOf, releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { readDraft } from '../draft/draftStore';
import { linkOf } from './daemonLink';
import { isStartable, startDaemonTab, watchDaemonHost } from './daemonStart';
import { FakeChatClient, freshHost, HELLO_ON, settle } from './daemonTestKit';
import { engineOf, engineSwitchOf } from './engineSwitch';
import { CONTROLS, chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { assistantBody, userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => ({ cols: 132, rows: 41 }),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const SLOT = 3;
const ENGINE = engineSwitchOf(HELLO_ON as never);
const tabs: string[] = [];

function openTab(options: Parameters<ReturnType<typeof useTerminalStore.getState>['openTab']>[3]) {
  const tabId = useTerminalStore.getState().openTab(SLOT, 'claude', '/work', {
    chat: true,
    ...options,
  });
  tabs.push(tabId);
  return tabId;
}

function client(): FakeChatClient {
  return new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chatHost.list', () => []);
}

const chat = (tabId: string) => useChatStore.getState().chats[tabId];

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
});

afterEach(() => {
  for (const tabId of tabs.splice(0)) {
    forgetChat(tabId);
    releaseChatHost(tabId);
    useTerminalStore.getState().closeTab(tabId);
  }
});

describe('starting a tab on the daemon’s engine', () => {
  it('asks `chat.start` for the tab’s host, at the terminal’s size, in the tab’s mode', async () => {
    const fake = client();
    const tabId = openTab({ mode: 'acceptEdits' });
    expect(await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {}, ENGINE)).toBe(
      true,
    );
    const [start] = fake.sent('chat.start') as Record<string, unknown>[];
    expect(start).toMatchObject({
      instance: INSTANCE,
      folder: '/work',
      host: 'h1',
      mode: 'acceptEdits',
      effort: 'xhigh',
      size: { cols: 132, rows: 41 },
    });
    expect(start?.key).toMatch(/^start-[\w-]+$/);
    expect(String(start?.key).length).toBeLessThanOrEqual(64);
    expect(start).not.toHaveProperty('resume');
    expect(engineOf(tabId)).toBe('daemon');
    expect(chatHostOf(tabId)).toMatchObject({ id: 'h1', engine: 'daemon', chat: chatRef() });
  });

  it('takes a saved conversation up, or forks it, as the tab says', async () => {
    const fake = client();
    const tabId = openTab({ resume: '99999999-2222-4333-8444-555555555555', fork: true });
    const launch = { resume: '99999999-2222-4333-8444-555555555555', fork: true };
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), launch, ENGINE);
    expect(fake.sent('chat.start')[0]).toMatchObject({
      resume: { session: '99999999-2222-4333-8444-555555555555', isFork: true },
    });
  });

  it('shows the conversation once the first snapshot comes, in the chat pane', async () => {
    const fake = client();
    const tabId = openTab({});
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {}, ENGINE);
    expect(fake.watch.params).toEqual({ chat: chatRef(), place: 'tab' });
    expect(chat(tabId)?.phase).toBe('starting');
    const log = new DaemonLog();
    log.add('user-1', userBody('hello'));
    log.add('assistant-2', assistantBody('hi there'));
    fake.watch.watching('main:tab').push('opened', log.opened());
    expect(chat(tabId)).toMatchObject({
      phase: 'active',
      pane: 'chat',
      sessionId: chatRef().session,
      model: CONTROLS.model,
    });
    expect(chat(tabId)?.items.map((item) => item.kind)).toEqual(['user', 'assistant']);
    expect(linkOf(tabId)?.viewer).toBe('main:tab');
    await settle();
    // What a session's view asks once it is up: its past sessions and its title, through `chat.ask`.
    const asked = fake.sent('chat.ask').map((params) => params as { question: { type: string } });
    expect(asked.map((params) => params.question.type)).toEqual(
      expect.arrayContaining(['list_sessions', 'read_title']),
    );
  });

  it('leaves a launch the contract cannot say to the app’s own engine', async () => {
    expect(isStartable('bypass', {})).toBe(false);
    expect(
      isStartable(undefined, {
        worktree: { name: null, base: 'fresh', setsBase: false, isExisting: false },
      }),
    ).toBe(false);
    expect(
      isStartable(undefined, {
        worktree: { name: 'feature', base: 'head', setsBase: true, isExisting: false },
      }),
    ).toBe(false);
    expect(
      isStartable(undefined, {
        worktree: { name: 'feature', base: 'fresh', setsBase: false, isExisting: false },
      }),
    ).toBe(true);
    const fake = client();
    const tabId = openTab({ mode: 'bypass' });
    expect(await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {}, ENGINE)).toBe(
      false,
    );
    expect(fake.sent('chat.start')).toEqual([]);
    expect(engineOf(tabId)).toBe('app');
  });

  it('says no when the daemon refuses the start, unsupported or not, and starts nothing', async () => {
    for (const refusal of ['unsupported', 'internal', 'busy']) {
      const fake = new FakeChatClient().answer('chat.start', () => {
        throw refusal === 'unsupported'
          ? { code: 'invalid_request', message: 'no', params: { reason: 'unsupported' } }
          : { code: refusal, message: 'no' };
      });
      const tabId = openTab({});
      expect(
        await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {}, ENGINE),
      ).toBe(false);
      expect(engineOf(tabId)).toBe('app');
      expect(fake.watches).toEqual([]);
      expect(useChatStore.getState().viewers[tabId]).toBeUndefined();
    }
  });
});

describe('a start refused with the engine off', () => {
  it('says no when the engine was turned off or paused since the hello, and starts nothing', async () => {
    for (const reason of ['engineOff', 'enginePaused']) {
      const fake = new FakeChatClient().answer('chat.start', () => {
        throw { code: 'invalid_request', message: 'off', params: { reason } };
      });
      const tabId = openTab({});
      expect(
        await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {}, ENGINE),
      ).toBe(false);
      expect(fake.sent('chat.start')).toHaveLength(1);
      expect(engineOf(tabId)).toBe('app');
      expect(fake.watches).toEqual([]);
      expect(useChatStore.getState().viewers[tabId]).toBeUndefined();
    }
  });
});

describe('a tab put back on the daemon’s engine', () => {
  it('watches the conversation its host names, after the last event it has', async () => {
    const fake = client().answer('chat.hello', () => HELLO_ON);
    const tabId = openTab({});
    const host = { ...freshHost('h1', INSTANCE), engine: 'daemon' as const, chat: chatRef() };
    await watchDaemonHost(tabId, fake as never, host);
    const log = new DaemonLog();
    log.add('user-1', userBody('before the reload'));
    fake.watch.push('opened', log.opened());
    expect(chat(tabId)?.phase).toBe('active');
    // The connection dropped: the watch opens again after what it holds, not afresh.
    fake.connect('reconnecting');
    fake.watch.end({ code: 'disconnected', message: 'gone' });
    expect(fake.watches).toHaveLength(1);
    fake.connect('connected');
    expect(fake.watches).toHaveLength(2);
    expect(fake.watch.params).toEqual({
      chat: chatRef(),
      epoch: 'epoch1',
      after: log.next - 1,
      place: 'tab',
    });
    // Watching it again while it is watched opens nothing more.
    await watchDaemonHost(tabId, fake as never, host);
    expect(fake.watches).toHaveLength(2);
    expect(readDraft(tabId).text).toBe('');
  });
});
