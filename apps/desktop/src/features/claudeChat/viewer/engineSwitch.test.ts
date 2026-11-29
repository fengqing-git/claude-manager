import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { DaemonError } from '@/ipc/errors';
import type { ChatHelloAnswer, ChatHost } from '@/ipc/types';
import { forgetChat } from '../bridgeSession';
import { restartTab, startTab } from '../chatStart';
import { useChatStore } from '../chatStore';
import { FakeChatClient, freshHost, HELLO_ON } from './daemonTestKit';
import { engineOf, engineSwitchOf, readEngineSwitch, startsOnAppInstead } from './engineSwitch';
import { chatRef, INSTANCE } from './fixtures/daemonLog';

const mocks = vi.hoisted(() => ({
  host: null as ChatHost | null,
  startChatBridge: vi.fn(async () => ['--plugin-dir', '/p']),
  reopenChat: vi.fn(async () => ['--resume', 's']),
  connectTerminal: vi.fn(),
  reconnectTerminal: vi.fn(),
}));

vi.mock('@/features/terminal/hostStart', () => ({
  prepareChatHost: async () => mocks.host,
}));
vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  connectTerminal: mocks.connectTerminal,
  reconnectTerminal: mocks.reconnectTerminal,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));
vi.mock('../bridgeSession', async (original) => ({
  ...(await original<typeof import('../bridgeSession')>()),
  startChatBridge: mocks.startChatBridge,
}));
vi.mock('../reopenChat', () => ({ reopenChat: mocks.reopenChat }));

const hello = (patch: Partial<ChatHelloAnswer>): ChatHelloAnswer =>
  ({ ...HELLO_ON, ...patch }) as ChatHelloAnswer;

describe('the engine switch', () => {
  it('is on only when the daemon turns it on, speaks this contract, and can run a tab', () => {
    expect(engineSwitchOf(hello({}))).toMatchObject({ isOn: true, reason: 'build' });
    expect(engineSwitchOf(hello({ engine: { isOn: false, reason: 'preference' } }))).toMatchObject({
      isOn: false,
      reason: 'preference',
    });
    expect(engineSwitchOf(hello({ engine: { isOn: false, reason: 'server' } })).reason).toBe(
      'server',
    );
    expect(engineSwitchOf(hello({ engine: undefined })).isOn).toBe(false);
    expect(engineSwitchOf(hello({ minProtocol: 2, protocol: 3 })).isOn).toBe(false);
    expect(engineSwitchOf(hello({ capabilities: ['images', 'queue'] })).isOn).toBe(false);
  });

  it('reads a daemon with no chat service, or any failure, as off', async () => {
    const unsupported = new DaemonError({
      code: 'invalid_request',
      message: 'no',
      params: { reason: 'unsupported' },
    });
    for (const error of [unsupported, new DaemonError({ code: 'internal', message: 'x' })]) {
      const switched = await readEngineSwitch({
        hello: () => Promise.reject(error),
      });
      expect(switched).toEqual({ isOn: false, reason: null, capabilities: [] });
    }
    expect(startsOnAppInstead(unsupported)).toBe('unsupported');
    expect(startsOnAppInstead(new DaemonError({ code: 'internal', message: 'x' }))).toBe(
      'internal',
    );
    expect(startsOnAppInstead(new DaemonError({ code: 'busy', message: 'x' }))).toBe('other');
  });

  it('tells a start refused with the engine off, by choice or by the server, from the others', () => {
    for (const reason of ['engineOff', 'enginePaused'] as const) {
      const refusal = new DaemonError({
        code: 'invalid_request',
        message: 'off',
        params: { reason },
      });
      expect(startsOnAppInstead(refusal)).toBe(reason);
    }
  });
});

describe('where a tab starts', () => {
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

  beforeEach(() => {
    useChatStore.setState({ chats: {}, viewers: {} });
    mocks.startChatBridge.mockClear();
    mocks.reopenChat.mockClear();
    mocks.connectTerminal.mockClear();
    mocks.reconnectTerminal.mockClear();
    fake = new FakeChatClient()
      .answer('chat.ask', () => ({ replies: [] }))
      .answer('chatHost.list', () => []);
    tabId = useTerminalStore.getState().openTab(7, 'claude', '/work', { chat: true });
    mocks.host = freshHost('h1', INSTANCE);
  });

  afterEach(() => {
    forgetChat(tabId);
    releaseChatHost(tabId);
    useTerminalStore.getState().closeTab(tabId);
  });

  const legacy = (starts = 0) => {
    expect(mocks.startChatBridge).toHaveBeenCalledTimes(1);
    expect(mocks.connectTerminal).toHaveBeenCalledWith(tabId, expect.anything(), {
      kind: 'claude',
      cwd: '/work',
      args: ['--plugin-dir', '/p'],
    });
    expect(engineOf(tabId)).toBe('app');
    expect(fake.sent('chat.start')).toHaveLength(starts);
    expect(useChatStore.getState().viewers[tabId]).toBeUndefined();
  };

  it('starts as in stage 1 when the switch is off, asking the daemon once', async () => {
    fake.answer('chat.hello', () => hello({ engine: { isOn: false, reason: 'build' } }));
    await startTab(tab(), target(), { newSession: 'n1' });
    legacy();
    expect(fake.sent('chat.hello')).toHaveLength(1);
    expect(mocks.startChatBridge.mock.calls[0]).toEqual([
      tabId,
      expect.anything(),
      '/work',
      undefined,
      undefined,
      undefined,
      undefined,
      'n1',
    ]);
  });

  it('starts as in stage 1 with no host, and in a host that already runs its programs', async () => {
    fake.answer('chat.hello', () => HELLO_ON);
    mocks.host = null;
    await startTab(tab(), target(), {});
    legacy();
    mocks.startChatBridge.mockClear();
    mocks.connectTerminal.mockClear();
    mocks.host = {
      ...freshHost('h1', INSTANCE),
      bridge: { state: { kind: 'running' }, first: 1, next: 9, size: null, hasViewer: true },
    } as ChatHost;
    await startTab(tab(), target(), {});
    legacy();
    expect(fake.sent('chat.hello')).toEqual([]);
  });

  it('starts on the daemon’s engine when the switch is on and the daemon takes it', async () => {
    fake
      .answer('chat.hello', () => HELLO_ON)
      .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }));
    await startTab(tab(), target(), {});
    expect(mocks.startChatBridge).not.toHaveBeenCalled();
    expect(mocks.connectTerminal).toHaveBeenCalledWith(tabId, expect.anything(), {
      kind: 'claude',
      cwd: '/work',
    });
    expect(engineOf(tabId)).toBe('daemon');
  });

  it('falls back to stage 1 when the daemon will not start it', async () => {
    fake
      .answer('chat.hello', () => HELLO_ON)
      .answer('chat.start', () => {
        throw new DaemonError({ code: 'internal', message: 'no engine' });
      });
    await startTab(tab(), target(), {});
    legacy(1);
  });

  it.each(['engineOff', 'enginePaused'])(
    'falls back to stage 1 when the engine went %s since the hello',
    async (reason) => {
      fake
        .answer('chat.hello', () => HELLO_ON)
        .answer('chat.start', () => {
          throw new DaemonError({ code: 'invalid_request', message: 'off', params: { reason } });
        });
      await startTab(tab(), target(), {});
      legacy(1);
    },
  );

  it('goes on watching a tab whose conversation the daemon already runs', async () => {
    fake.answer('chat.hello', () => HELLO_ON);
    mocks.host = { ...freshHost('h1', INSTANCE), engine: 'daemon', chat: chatRef() };
    await startTab(tab(), target(), {});
    expect(fake.sent('chat.start')).toEqual([]);
    expect(fake.watches).toHaveLength(1);
    expect(engineOf(tabId)).toBe('daemon');
  });

  it('decides again when an ended tab starts over: off goes back to stage 1', async () => {
    fake
      .answer('chat.hello', () => HELLO_ON)
      .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }));
    await startTab(tab(), target(), {});
    expect(engineOf(tabId)).toBe('daemon');
    fake.answer('chat.hello', () => hello({ engine: { isOn: false, reason: 'server' } }));
    mocks.host = freshHost('h2', INSTANCE);
    await restartTab(tab(), target(), { kind: 'claude', cwd: '/work' });
    expect(engineOf(tabId)).toBe('app');
    expect(mocks.reopenChat).toHaveBeenCalledTimes(1);
    expect(mocks.reconnectTerminal).toHaveBeenCalledWith(tabId, expect.anything(), {
      kind: 'claude',
      cwd: '/work',
      args: ['--resume', 's'],
    });
  });
});
