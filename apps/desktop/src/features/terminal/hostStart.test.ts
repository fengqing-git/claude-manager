import { afterEach, describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { ChatHost, ChatHostQuery, NewChatHost } from '@/ipc/types';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { hostErrorOf, onHostReplaced, prepareChatHost } from './hostStart';
import { releaseLeftHosts } from './leftHosts';
import { useTerminalStore } from './terminalStore';

const CWD = '/Users/me/Developer/app';

/**
 * A background service with `kept` hosts that makes new ones as asked, or refuses to. One of them
 * says `next` when it gives `older` for that.
 */
function service(kept: ChatHost[], refuse = false, older: ChatHost[] = []) {
  const created: NewChatHost[] = [];
  const fake = fakeClient((method, params) => {
    if (method === 'chatHost.list') return (params as ChatHostQuery).after ? older : kept;
    if (method !== 'chatHost.create') return null;
    if (refuse) throw new DaemonError(apiError('invalid_request', 'unknown method'));
    created.push(params as NewChatHost);
    return liveHost(
      { id: 'new' },
      { id: `made-${created.length}`, record: (params as NewChatHost).record },
    );
  });
  return {
    ...fake,
    created,
    target: { client: fake.client, instance: 'work', appVersion: '1.0.0' },
  };
}

const methods = (client: ReturnType<typeof service>['client']) =>
  client.call.mock.calls.map(([method]) => method);

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetHostRecords();
  resetChatHosts();
});

describe('the host a chat tab starts in', () => {
  it('is a new one for a new tab, holding the tab’s record, made once however often asked', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const { target, created } = service([]);
    const [first, again] = await Promise.all([
      prepareChatHost(tabId, target),
      prepareChatHost(tabId, target),
    ]);
    expect(first).toBe(again);
    expect(created).toEqual([
      {
        instance: 'work',
        cwd: CWD,
        record: { v: 1, tab: expect.objectContaining({ id: tabId, order: 0, isActive: true }) },
      },
    ]);
    expect(chatHostOf(tabId)?.id).toBe('made-1');
  });

  it('stays the one it has while that still runs under this version', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const kept = liveHost({ id: tabId });
    const { client, target } = service([kept]);
    holdChatHost(tabId, kept, client);
    expect((await prepareChatHost(tabId, target))?.id).toBe(kept.id);
    expect(methods(client)).toEqual(['chatHost.list']);
  });

  it('moves to a new host when its programs ended, the chat’s part along, the old one ending once the conversation goes on', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const ended = liveHost(
      { id: tabId },
      {
        state: { kind: 'ended', endedBy: 'daemon_restarted' },
        record: { v: 1, tab: { id: tabId, order: 0, title: 'app' }, chat: { draft: 'kept' } },
      },
    );
    const { client, target, created } = service([ended]);
    holdChatHost(tabId, ended, client);
    const moved: string[] = [];
    const stop = onHostReplaced(async (tab, previous, next) => {
      moved.push(`${tab}: ${previous.id} → ${next.id}`);
      expect(methods(client)).not.toContain('chatHost.end');
    });
    const host = await prepareChatHost(tabId, target);
    stop();
    expect(created[0]?.record).toMatchObject({ chat: { draft: 'kept' } });
    expect(host?.id).toBe('made-1');
    await expect.poll(() => moved).toEqual([`${tabId}: ${ended.id} → made-1`]);
    // What the background service kept of the conversation is taken up from there first.
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(methods(client)).not.toContain('chatHost.end');
    releaseLeftHosts(tabId);
    await expect.poll(() => methods(client)).toContain('chatHost.end');
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: ended.id });
  });

  it('leaves the old one alone when the conversation goes on there after all', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const { terminal } = liveHost({ id: tabId });
    const rebuilding = liveHost(
      { id: tabId },
      {
        engine: 'daemon',
        terminal: { ...terminal, state: { kind: 'exited' } } as ChatHost['terminal'],
        chat: { instance: 'work', session: '11111111-2222-4333-8444-555555555555' },
        recovery: {
          state: 'rebuilding',
          cause: 'claudeEnded',
          attempt: 1,
          at: '2026-01-01T00:00:00Z',
        },
      },
    );
    const { client, target } = service([rebuilding]);
    holdChatHost(tabId, rebuilding, client);
    expect((await prepareChatHost(tabId, target))?.id).toBe('made-1');
    // The background service had gone on with it by itself: the tab joins it there again.
    holdChatHost(tabId, rebuilding, client);
    releaseLeftHosts(tabId);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(methods(client)).not.toContain('chatHost.end');
    expect(chatHostOf(tabId)?.id).toBe(rebuilding.id);
  });

  it('stays the ended one while no new one can be made, for the next try to take up from', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const ended = liveHost(
      { id: tabId },
      { state: { kind: 'ended', endedBy: 'daemon_restarted' } },
    );
    const full = service([ended], true);
    holdChatHost(tabId, ended, full.client);
    expect(await prepareChatHost(tabId, full.target)).toBeNull();
    expect(hostErrorOf(tabId)?.code).toBe('invalid_request');
    expect(chatHostOf(tabId)?.id).toBe(ended.id);
    expect(methods(full.client)).not.toContain('chatHost.end');
    const { client, target } = service([ended]);
    expect((await prepareChatHost(tabId, target))?.id).toBe('made-1');
    expect(hostErrorOf(tabId)).toBeNull();
    releaseLeftHosts(tabId);
    await expect.poll(() => methods(client)).toContain('chatHost.end');
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: ended.id });
  });

  it('is not gone when only a later answer of the service has it', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const over = { state: { kind: 'ended', endedBy: 'daemon_restarted' } } as const;
    const ended = liveHost({ id: tabId }, over);
    const newer = liveHost({ id: 'newer' }, { ...over, next: 'p1' });
    const full = service([newer], true, [ended]);
    holdChatHost(tabId, ended, full.client);
    expect(await prepareChatHost(tabId, full.target)).toBeNull();
    expect(chatHostOf(tabId)?.id).toBe(ended.id);
    const { client, target } = service([newer], false, [ended]);
    expect((await prepareChatHost(tabId, target))?.id).toBe('made-1');
    releaseLeftHosts(tabId);
    await expect.poll(() => methods(client)).toContain('chatHost.end');
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: ended.id });
  });

  it('stays the one it has when the connection is lost, and is forgotten once it is gone', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const kept = liveHost({ id: tabId });
    const { client } = fakeClient(() => {
      throw new DaemonError(apiError('disconnected', 'lost'));
    });
    holdChatHost(tabId, kept, client);
    const lost = { client, instance: 'work', appVersion: '1.0.0' };
    expect(await prepareChatHost(tabId, lost)).toBeNull();
    expect(chatHostOf(tabId)?.id).toBe(kept.id);
    expect(await prepareChatHost(tabId, service([], true).target)).toBeNull();
    expect(chatHostOf(tabId)).toBeNull();
  });

  it('ends one that still runs under another version of the app as it moves on', async () => {
    const tabId = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const older = liveHost({ id: tabId }, { appVersion: '0.9.0' });
    const { client, target } = service([older]);
    holdChatHost(tabId, older, client);
    expect((await prepareChatHost(tabId, target))?.id).toBe('made-1');
    await expect.poll(() => methods(client)).toContain('chatHost.end');
    expect(client.call).toHaveBeenLastCalledWith('chatHost.end', { host: older.id });
  });

  it('is none for other tabs, and none when the background service holds no chats', async () => {
    const shell = useTerminalStore.getState().openTab(1, 'shell', CWD);
    const chat = useTerminalStore.getState().openTab(1, 'claude', CWD, { chat: true });
    const { client, target } = service([], true);
    expect(await prepareChatHost(shell, target)).toBeNull();
    expect(methods(client)).toEqual([]);
    expect(await prepareChatHost(chat, target)).toBeNull();
    expect(chatHostOf(chat)).toBeNull();
  });
});
