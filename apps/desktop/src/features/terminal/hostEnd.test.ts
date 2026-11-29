import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { applyChatHostEvent, chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { endChatHost } from './hostEnd';
import { hostRecordOf, patchHostRecord, resetHostRecords } from './hostRecord';

const toasts = vi.hoisted(() => ({ shown: [] as { action?: { onAction: () => void } }[] }));
vi.mock('@/ui/Toast', () => ({
  showToast: (message: { action?: { onAction: () => void } }) => {
    toasts.shown.push(message);
    return 'toast';
  },
}));

const bridge = (kind: 'running' | 'exited'): ChatHost['bridge'] => ({
  state: { kind },
  first: 1,
  next: 4,
  size: null,
  hasViewer: true,
});

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  resetHostRecords();
  resetChatHosts();
  toasts.shown.length = 0;
  vi.useRealTimers();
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

  it('waits for a bridge that still removes a worktree, saying meanwhile the tab was closed', async () => {
    const { client } = fakeClient();
    const host = liveHost({ id: 'tab-2' }, { bridge: bridge('running') });
    holdChatHost('tab-2', host, client);
    endChatHost('tab-2');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.update', {
      host: 'host-tab-2',
      record: { v: 1, tab: { id: 'tab-2', order: 0, title: 'app', isClosing: true } },
      revision: 1,
    });
    applyChatHostEvent({ event: 'chatHost.changed', data: host });
    expect(client.call).toHaveBeenCalledTimes(1);
    applyChatHostEvent({ event: 'chatHost.changed', data: { ...host, bridge: bridge('exited') } });
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-2' });
  });

  it('ends it anyway once the bridge has had long enough', async () => {
    const { client } = fakeClient();
    holdChatHost('tab-3', liveHost({ id: 'tab-3' }, { bridge: bridge('running') }), client);
    endChatHost('tab-3');
    await vi.advanceTimersByTimeAsync(5 * 60_000);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: 'host-tab-3' });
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

  it('ends a conversation the desktop started, whoever else watches it', () => {
    const { client } = fakeClient();
    const own = phoneTab({ record: { v: 1, tab: { id: 'tab-p', order: 0, title: 'app' } } });
    holdChatHost('tab-p', own, client);
    endChatHost('tab-p');
    expect(client.call).toHaveBeenCalledExactlyOnceWith('chatHost.end', { host: 'host-tab-p' });
  });
});
