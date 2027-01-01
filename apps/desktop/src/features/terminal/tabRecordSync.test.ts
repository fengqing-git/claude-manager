import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { INITIAL_CHAT } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { UpdateChatHost } from '@/ipc/types';
import { holdChatHost, resetChatHosts } from './chatHosts';
import { fakeClient, liveHost } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { currentTabRecord } from './tabRecord';
import { keepTabRecords } from './tabRecordSync';
import { useTerminalStore } from './terminalStore';

const CWD = '/Users/me/Developer/app';
let stop: () => void = () => {};

/** Two held chat tabs, and the records their hosts are sent. */
function heldTabs() {
  const store = useTerminalStore.getState();
  const first = store.openTab(1, 'claude', CWD, { chat: true });
  const second = store.openTab(1, 'claude', CWD, { chat: true });
  const { client } = fakeClient(async (method, params) => {
    const update = params as UpdateChatHost;
    return method === 'chatHost.update'
      ? liveHost({ id: 'x' }, { id: update.host, record: update.record, revision: 2 })
      : null;
  });
  // Their hosts have them as they are now.
  for (const id of [first, second]) {
    holdChatHost(id, liveHost({ id }, { record: { v: 1, tab: currentTabRecord(id) } }), client);
  }
  stop = keepTabRecords();
  const sent = () =>
    client.call.mock.calls
      .filter(([method]) => method === 'chatHost.update')
      .map(([, params]) => params as UpdateChatHost)
      .map((update) => ({ host: update.host, tab: update.record.tab }));
  return { first, second, sent };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
  resetHostRecords();
  resetChatHosts();
  vi.useRealTimers();
});

describe('a held tab’s place in its host’s record', () => {
  it('follows the tab: its order, selection and settings', async () => {
    const { first, second, sent } = heldTabs();
    const store = useTerminalStore.getState();
    store.arrange(1, [second, first]);
    store.setParent(first, second);
    store.holdSession(first, '0f8fad5b-d9cb-469f-a165-70867728950e');
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent()).toHaveLength(2);
    expect(sent()).toEqual(
      expect.arrayContaining([
        {
          host: `host-${first}`,
          tab: expect.objectContaining({
            id: first,
            order: 1,
            parent: second,
            resume: '0f8fad5b-d9cb-469f-a165-70867728950e',
          }),
        },
        {
          host: `host-${second}`,
          tab: expect.objectContaining({ id: second, order: 0, isActive: true }),
        },
      ]),
    );
  });

  it('keeps which view was on screen', async () => {
    const { second, sent } = heldTabs();
    useChatStore.setState({ chats: { [second]: { ...INITIAL_CHAT, pane: 'chat' } } });
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent().find((update) => update.host === `host-${second}`)?.tab).toMatchObject({
      pane: 'chat',
    });
  });

  it('stays the one on screen while the person goes on in its terminal', async () => {
    const { second, sent } = heldTabs();
    const session = '0f8fad5b-d9cb-469f-a165-70867728950e';
    const store = useTerminalStore.getState();
    store.holdSession(second, session);
    store.openTab(1, 'shell', CWD, { continues: { provider: 'codex', session, folder: CWD } });
    await vi.advanceTimersByTimeAsync(1000);
    expect(sent().findLast((update) => update.host === `host-${second}`)?.tab).toMatchObject({
      resume: session,
      isActive: true,
    });
  });

  it('is saved at once when the tabs leave the window as the app quits', async () => {
    const { first, sent } = heldTabs();
    useTerminalStore
      .getState()
      .arrange(1, [...(useTerminalStore.getState().order[1] ?? [])].reverse());
    useTerminalStore.getState().closeAll();
    await vi.advanceTimersByTimeAsync(0);
    expect(sent().map((update) => update.host)).toContain(`host-${first}`);
  });

  it('writes nothing while nothing changed', async () => {
    const { sent } = heldTabs();
    useTerminalStore.getState().updateTab(useTerminalStore.getState().order[1]?.[0] ?? '', {
      phase: 'ready',
    });
    await vi.advanceTimersByTimeAsync(2000);
    expect(sent()).toEqual([]);
  });
});
