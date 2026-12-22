import { afterEach, describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { ChatHost, NewChatHost } from '@/ipc/types';
import { chatHostOf, holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { onHostReplaced, prepareChatHost } from './hostStart';
import { releaseLeftHosts } from './leftHosts';
import { useTerminalStore } from './terminalStore';

const CWD = '/Users/me/Developer/app';

/** A background service with `kept` hosts that makes new ones as asked, or refuses to. */
function service(kept: ChatHost[], refuse = false) {
  const created: NewChatHost[] = [];
  const fake = fakeClient((method, params) => {
    if (method === 'chatHost.list') return kept;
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
