import { afterEach, describe, expect, it, vi } from 'vitest';
import { fakeClient, liveHost } from '@/features/terminal/heldTestKit';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost, ChatHostQuery } from '@/ipc/types';
import { findTab, RETURN_MS } from './findTab';

const CHAT = { instance: 'work', session: '0192f7a0-0006-7000-8001-000000000005' };
const OTHER = { ...CHAT, session: '0192f7a0-0006-7000-8001-000000000006' };
const store = () => useTerminalStore.getState();

const openTab = () => store().openTab(1, 'claude', '/work', { chat: true, resume: CHAT.session });

/** The daemon with these hosts. */
const keeping = (...hosts: ChatHost[]) => fakeClient(() => hosts).client;

const held = (change: Partial<ChatHost> = {}, tab: Record<string, unknown> = {}) =>
  liveHost({ id: 'held', ...tab }, { engine: 'daemon', chat: CHAT, ...change });

const returned: TerminalTab = {
  id: 'held',
  slot: 1,
  kind: 'claude',
  cwd: '/work',
  chat: true,
  title: 'work',
  phase: 'connecting',
  exitCode: null,
  endedByStop: false,
  error: null,
};

afterEach(() => {
  vi.useRealTimers();
  store().closeAll();
});

describe('the tab with a conversation', () => {
  it('is the one that runs it, else the one it ended in', async () => {
    const client = keeping();
    const ended = openTab();
    store().updateTab(ended, { phase: 'exited' });
    expect(await findTab(client, 1, CHAT)).toBe(ended);
    const running = openTab();
    expect(await findTab(client, 1, CHAT)).toBe(running);
    expect(client.call).not.toHaveBeenCalled();
  });

  it('is waited for while the window puts it back', async () => {
    const client = keeping(held());
    const found = findTab(client, 1, CHAT);
    await vi.waitFor(() => expect(client.call).toHaveBeenCalled());
    store().openTab(1, 'shell', '/work');
    store().restoreTabs(1, [returned], null);
    expect(await found).toBe('held');
  });

  it('is found though its host ended long ago and only a later answer has it', async () => {
    const older = held({ state: { kind: 'ended', endedBy: 'exited' } });
    const newer = liveHost({ id: 'newer' }, { chat: OTHER, next: 'p1' });
    const { client } = fakeClient((_, params) =>
      (params as ChatHostQuery).after ? [older] : [newer],
    );
    const found = findTab(client, 1, CHAT);
    await vi.waitFor(() => expect(client.call).toHaveBeenCalledTimes(2));
    store().restoreTabs(1, [returned], null);
    expect(await found).toBe('held');
  });

  it('is none that does not come back in time', async () => {
    vi.useFakeTimers();
    const found = findTab(keeping(held()), 1, CHAT);
    await vi.advanceTimersByTimeAsync(RETURN_MS);
    expect(await found).toBeNull();
  });

  it('is none that is being closed, that a phone’s conversation never had, or of another', async () => {
    const hosts = [
      held({}, { isClosing: true }),
      held({ record: { v: 1 } }),
      held({ chat: OTHER }),
    ];
    for (const host of hosts) expect(await findTab(keeping(host), 1, CHAT)).toBeNull();
    expect(await findTab(keeping(), 1, CHAT)).toBeNull();
  });

  it('is none the window has not when the daemon cannot say', async () => {
    const { client } = fakeClient(() => {
      throw new Error('the connection to the daemon was lost');
    });
    expect(await findTab(client, 1, CHAT)).toBeNull();
  });
});
