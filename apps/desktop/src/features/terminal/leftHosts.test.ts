import { afterEach, describe, expect, it } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { applyChatHostEvent, resetChatHosts } from './chatHosts';
import { liveHost } from './heldTestKit';
import { chatLeftBy, handOnLeftHosts, leaveHost, releaseLeftHosts } from './leftHosts';
import { useTerminalStore } from './terminalStore';

const chatOf = (id: string) => ({ instance: 'work', session: `session-of-${id}` });

/** A host the daemon ran a conversation in until its `claude` ended. */
const ended = (id: string, change: Partial<ChatHost> = {}) =>
  liveHost(
    { id },
    {
      state: { kind: 'ended', endedBy: 'daemon_restarted' },
      engine: 'daemon',
      chat: chatOf(id),
      ...change,
    },
  );

const openTab = () => useTerminalStore.getState().openTab(1, 'claude', '/work', { chat: true });

/** The tab moves on from the host; `mayEnd` once that one may end. */
function leave(tabId: string, host: ChatHost) {
  const left = { mayEnd: false };
  void leaveHost(tabId, host).then(() => {
    left.mayEnd = true;
  });
  return left;
}

const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

afterEach(() => {
  useTerminalStore.getState().closeAll();
  resetChatHosts();
});

describe('an ended host a chat tab moved on from', () => {
  it('may end once that tab’s conversation goes on, not another’s', async () => {
    const [tabId, other] = [openTab(), openTab()];
    const own = leave(tabId, ended('one'));
    const others = leave(other, ended('two'));
    await settle();
    expect([own.mayEnd, others.mayEnd]).toEqual([false, false]);
    releaseLeftHosts(tabId);
    await settle();
    expect([own.mayEnd, others.mayEnd]).toEqual([true, false]);
  });

  it('stays as well while only its bridge has yet to end', async () => {
    const tabId = openTab();
    const { terminal } = liveHost({ id: 'one' });
    const exited = { ...terminal, state: { kind: 'exited' } } as ChatHost['terminal'];
    const left = leave(tabId, ended('one', { state: { kind: 'live' }, terminal: exited }));
    await settle();
    expect(left.mayEnd).toBe(false);
    expect(chatLeftBy(tabId)).toEqual(chatOf('one'));
    releaseLeftHosts(tabId);
    await settle();
    expect(left.mayEnd).toBe(true);
  });

  it('may end with its tab, and is let go when it went by itself', async () => {
    const tabId = openTab();
    const gone = leave(tabId, ended('one'));
    const kept = leave(tabId, ended('two'));
    applyChatHostEvent({
      event: 'chatHost.removed',
      data: { id: 'host-one', instance: 'work' },
    } as Parameters<typeof applyChatHostEvent>[0]);
    await settle();
    expect([gone.mayEnd, kept.mayEnd]).toEqual([true, false]);
    useTerminalStore.getState().closeTab(tabId);
    await settle();
    expect(kept.mayEnd).toBe(true);
    expect(chatLeftBy(tabId)).toBeNull();
  });

  it('names the conversation that ran there last, until it goes on', () => {
    const tabId = openTab();
    expect(chatLeftBy(tabId)).toBeNull();
    void leaveHost(tabId, ended('one'));
    void leaveHost(tabId, ended('two'));
    // One of the app's own engine ran none the daemon could take up.
    void leaveHost(tabId, ended('three', { engine: 'app', chat: null }));
    expect(chatLeftBy(tabId)).toEqual(chatOf('two'));
    expect(chatLeftBy(openTab())).toBeNull();
    releaseLeftHosts(tabId);
    expect(chatLeftBy(tabId)).toBeNull();
  });

  it('waits for the tab its conversation goes on in, handed on to it', async () => {
    const [from, to] = [openTab(), openTab()];
    const left = leave(from, ended('one'));
    handOnLeftHosts(from, to);
    useTerminalStore.getState().closeTab(from);
    await settle();
    expect(left.mayEnd).toBe(false);
    expect(chatLeftBy(to)).toEqual(chatOf('one'));
    releaseLeftHosts(to);
    await settle();
    expect(left.mayEnd).toBe(true);
  });
});

it('keeps no host that still runs: nothing may start beside its claude', async () => {
  const tabId = openTab();
  const running = leave(tabId, liveHost({ id: 'one' }, { engine: 'daemon', chat: chatOf('one') }));
  await settle();
  expect(running.mayEnd).toBe(true);
  expect(chatLeftBy(tabId)).toBeNull();
});
