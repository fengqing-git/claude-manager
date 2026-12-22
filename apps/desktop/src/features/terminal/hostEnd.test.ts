import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { ChatHost, UpdateChatHost } from '@/ipc/types';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { endChatHost, handOnChatHost } from './hostEnd';
import { hostRecordOf, patchHostRecord, resetHostRecords } from './hostRecord';
import { releaseLeftHosts } from './leftHosts';
import { useTerminalStore } from './terminalStore';

type Shown = { title?: string; action?: { onAction: () => void } };
const toasts = vi.hoisted(() => ({ shown: [] as Shown[] }));
vi.mock('@/ui/Toast', () => ({
  showToast: (message: Shown) => {
    toasts.shown.push(message);
    return 'toast';
  },
}));

const removals = vi.hoisted(() => new Map<string, Promise<void>>());
vi.mock('@/features/claudeChat/viewer/daemonAsk', () => ({
  detachedPortSettled: (tabId: string) => removals.get(tabId) ?? null,
}));

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  useChatStore.setState({ chats: {} });
  resetHostRecords();
  resetChatHosts();
  toasts.shown.length = 0;
  removals.clear();
  vi.useRealTimers();
});

describe('closing a tab whose conversation goes on in another', () => {
  let next = '';

  beforeEach(() => {
    next = useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });
  });

  afterEach(() => useTerminalStore.getState().closeAll());

  it('keeps the host it ended in until the other took up what was kept there', async () => {
    const { client } = fakeClient();
    const ended = { kind: 'ended', endedBy: 'exited' } as const;
    holdChatHost('tab-1', liveHost({ id: 'tab-1' }, { state: ended }), client);
    handOnChatHost('tab-1', next);
    endChatHost('tab-1');
    await vi.advanceTimersByTimeAsync(0);
    // The app going meanwhile does not bring the closed tab back.
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.update', {
      host: 'host-tab-1',
      record: { v: 1, tab: { id: 'tab-1', order: 0, title: 'app', isClosing: true } },
      revision: 1,
    });
    releaseLeftHosts(next);
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-1' });
  });

  it('keeps one whose bridge has yet to end just the same', async () => {
    const { client } = fakeClient();
    const { terminal } = liveHost({ id: 'tab-1' });
    const exited = { ...terminal, state: { kind: 'exited' } } as ChatHost['terminal'];
    const going = liveHost({ id: 'tab-1' }, { engine: 'daemon', terminal: exited });
    holdChatHost('tab-1', going, client);
    handOnChatHost('tab-1', next);
    endChatHost('tab-1');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).not.toHaveBeenCalledWith('chatHost.end', expect.anything());
    releaseLeftHosts(next);
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-1' });
  });

  it('leaves it to the other for good once that one goes on in it, no longer as a closed tab’s', async () => {
    const { terminal } = liveHost({ id: 'tab-1' });
    const exited = { ...terminal, state: { kind: 'exited' } } as ChatHost['terminal'];
    let kept = liveHost({ id: 'tab-1' }, { engine: 'daemon', terminal: exited });
    const { client } = fakeClient((method, params) => {
      if (method === 'chatHost.list') return [kept];
      if (method !== 'chatHost.update') return null;
      const { record, revision } = params as UpdateChatHost;
      if (revision !== kept.revision) throw { code: 'conflict', message: 'changed' };
      kept = { ...kept, record, revision: revision + 1 };
      return kept;
    });
    holdChatHost('tab-1', kept, client);
    handOnChatHost('tab-1', next);
    endChatHost('tab-1');
    await vi.advanceTimersByTimeAsync(0);
    expect(kept.record.tab).toMatchObject({ id: 'tab-1', isClosing: true });
    // The background service rebuilt the conversation there by itself, and the other joined it.
    holdChatHost(next, kept, client);
    releaseLeftHosts(next);
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).not.toHaveBeenCalledWith('chatHost.end', expect.anything());
    expect(kept.record.tab).toMatchObject({ id: next });
    expect(kept.record.tab).not.toHaveProperty('isClosing');
  });

  it('ends one whose programs still run with the tab', async () => {
    const { client } = fakeClient();
    holdChatHost('tab-1', liveHost({ id: 'tab-1' }), client);
    handOnChatHost('tab-1', next);
    expect(chatHostOf('tab-1')?.id).toBe('host-tab-1');
    endChatHost('tab-1');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-1' });
  });
});

describe('closing a held chat tab', () => {
  it('ends its host at once, and forgets what its record had waiting', async () => {
    const { client } = fakeClient();
    holdChatHost('tab-1', liveHost({ id: 'tab-1' }), client);
    void patchHostRecord('tab-1', 'chat', { draft: 'gone with it' });
    endChatHost('tab-1');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-1' });
    expect(chatHostOf('tab-1')).toBeNull();
    expect(hostRecordOf('tab-1')).toBeNull();
    await vi.advanceTimersByTimeAsync(2000);
    expect(client.call).toHaveBeenCalledTimes(1);
  });

  it('waits for a worktree removed through it, saying meanwhile the tab was closed', async () => {
    const { client } = fakeClient();
    let done: () => void = () => {};
    removals.set(
      'tab-2',
      new Promise<void>((resolve) => {
        done = resolve;
      }),
    );
    holdChatHost('tab-2', liveHost({ id: 'tab-2' }), client);
    endChatHost('tab-2');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.update', {
      host: 'host-tab-2',
      record: { v: 1, tab: { id: 'tab-2', order: 0, title: 'app', isClosing: true } },
      revision: 1,
    });
    done();
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-2' });
  });

  it('does nothing for a tab without a host', () => {
    const { client } = fakeClient();
    endChatHost('plain-tab');
    expect(client.call).not.toHaveBeenCalled();
  });
});

describe('closing a tab on a conversation the phone started', () => {
  const phoneTab = (change: Partial<ChatHost> = {}) =>
    liveHost(
      { id: 'tab-p' },
      {
        engine: 'daemon',
        chat: { instance: 'work', session: '33333333-2222-4333-8444-555555555555' },
        record: { v: 1, tab: { id: 'tab-p', order: 0, title: 'app' }, origin: 'phone' },
        ...change,
      },
    );

  it('gives it back to the phone, still running, and lets the person end it from the notice', async () => {
    const { client } = fakeClient();
    holdChatHost('tab-p', phoneTab(), client);
    endChatHost('tab-p');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.update', {
      host: 'host-tab-p',
      record: { madeFor: 'phone' },
      revision: 1,
    });
    expect(chatHostOf('tab-p')).toBeNull();
    expect(toasts.shown).toHaveLength(1);
    toasts.shown[0]?.action?.onAction();
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-p' });
  });

  it('gives it back over a revision another window wrote meanwhile', async () => {
    let updates = 0;
    const { client } = fakeClient((method) => {
      if (method === 'chatHost.list') return [phoneTab({ revision: 5 })];
      if (method === 'chatHost.update' && updates++ === 0) {
        throw { code: 'conflict', message: 'changed', params: { revision: '5' } };
      }
      return null;
    });
    holdChatHost('tab-p', phoneTab(), client);
    endChatHost('tab-p');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.update', {
      host: 'host-tab-p',
      record: { madeFor: 'phone' },
      revision: 5,
    });
    expect(toasts.shown).toHaveLength(1);
  });

  it('ends one whose `claude` is no longer running, as any other', async () => {
    const { client } = fakeClient();
    const exited = { ...phoneTab().terminal, state: { kind: 'exited' } } as ChatHost['terminal'];
    holdChatHost('tab-p', phoneTab({ terminal: exited }), client);
    endChatHost('tab-p');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-p' });
    expect(toasts.shown).toEqual([]);
  });

  it('ends a crew member’s host as any other, giving it to no phone or plugin', () => {
    const { client } = fakeClient();
    const member = phoneTab({
      record: { madeFor: 'team', team: 'gab123', goal: 'oab123', task: 'tab123' },
    });
    holdChatHost('tab-p', member, client);
    endChatHost('tab-p');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-p' });
    expect(toasts.shown).toEqual([]);
  });

  it('ends a conversation the desktop started, whoever else watches it', () => {
    const { client } = fakeClient();
    const own = phoneTab({ record: { v: 1, tab: { id: 'tab-p', order: 0, title: 'app' } } });
    holdChatHost('tab-p', own, client);
    endChatHost('tab-p');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-p' });
  });
});

describe('closing a tab on a conversation a plugin opened', () => {
  const TIDY = { id: 'p1', slug: 'tidy', name: 'Tidy' };
  const pluginTab = (change: Partial<ChatHost> = {}) =>
    liveHost(
      { id: 'tab-g' },
      {
        engine: 'daemon',
        chat: { instance: 'work', session: '33333333-2222-4333-8444-555555555556' },
        record: {
          v: 1,
          tab: { id: 'tab-g', order: 0, title: 'app' },
          origin: 'plugin',
          plugin: TIDY,
        },
        ...change,
      },
    );

  it('gives it back to the plugin, still running, and lets the person end it from the notice', async () => {
    const { client } = fakeClient();
    holdChatHost('tab-g', pluginTab(), client);
    endChatHost('tab-g');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.update', {
      host: 'host-tab-g',
      record: { madeFor: 'plugin', plugin: TIDY },
      revision: 1,
    });
    expect(toasts.shown).toHaveLength(1);
    expect(toasts.shown[0]?.title).toBe('對話仍由插件「Tidy」進行');
    toasts.shown[0]?.action?.onAction();
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-g' });
  });

  it('keeps one the person sent something in: it is theirs, and ends with the tab', async () => {
    const framed =
      '[Message from plugin “Tidy”, not from the person, your pilot or Claude Manager.]\n' +
      '<<<plugin 0a1b2c3d4e5f>>>\nList the TODOs\n<<<end 0a1b2c3d4e5f>>>';
    const said = (id: string, text: string) => ({ kind: 'user' as const, id, text, images: [] });
    useChatStore.setState({
      chats: {
        'tab-g': { ...INITIAL_CHAT, items: [said('u1', framed), said('u2', 'and my own words')] },
      },
    });
    const { client } = fakeClient();
    holdChatHost('tab-g', pluginTab(), client);
    endChatHost('tab-g');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-g' });
    expect(toasts.shown).toEqual([]);
  });

  it('gives back one the person only looked at, whose words are all the plugin’s', async () => {
    const framed =
      '[Message from plugin “Tidy”, not from the person, your pilot or Claude Manager.]\n' +
      '<<<plugin 0a1b2c3d4e5f>>>\nList the TODOs\n<<<end 0a1b2c3d4e5f>>>';
    useChatStore.setState({
      chats: {
        'tab-g': {
          ...INITIAL_CHAT,
          items: [{ kind: 'user', id: 'u1', text: framed, images: [] }],
        },
      },
    });
    const { client } = fakeClient();
    holdChatHost('tab-g', pluginTab(), client);
    endChatHost('tab-g');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenCalledWith('chatHost.update', {
      host: 'host-tab-g',
      record: { madeFor: 'plugin', plugin: TIDY },
      revision: 1,
    });
  });

  it('ends one the service says the person took over, with no word of the plugin', async () => {
    const { client } = fakeClient((method) => {
      if (method === 'chatHost.update') {
        throw { code: 'invalid_request', message: 'theirs', params: { reason: 'taken_over' } };
      }
      return null;
    });
    holdChatHost('tab-g', pluginTab(), client);
    endChatHost('tab-g');
    await vi.advanceTimersByTimeAsync(0);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-g' });
    expect(toasts.shown).toEqual([]);
  });

  it('ends one whose `claude` is no longer running, as any other', () => {
    const { client } = fakeClient();
    const exited = { ...pluginTab().terminal, state: { kind: 'exited' } } as ChatHost['terminal'];
    holdChatHost('tab-g', pluginTab({ terminal: exited }), client);
    endChatHost('tab-g');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-g' });
    expect(toasts.shown).toEqual([]);
  });
});
