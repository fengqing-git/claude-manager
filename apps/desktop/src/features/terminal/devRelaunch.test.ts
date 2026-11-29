import { QueryClient } from '@tanstack/react-query';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { reopenChat } from '@/features/claudeChat/reopenChat';
import { currentUpdateWait, waitForTurns } from '@/features/updates/updateWaitStore';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { CWD } from '@/ipc/mock/scripts/chatHarness';
import { sampleInstance } from '@/test/fixtures';
import { chatHostOf, resetChatHosts } from './chatHosts';
import { reopenChatTab } from './chatTabReopen';
import { type RelaunchKind, simulateRelaunch } from './devRelaunch';
import { terminalLog } from './heldTestKit';
import { resetHostRecords } from './hostRecord';
import { resetHostRestore, restoreHeldTabs } from './hostRestore';
import { prepareChatHost } from './hostStart';
import {
  connectTerminal,
  disposeTerminal,
  mountTerminal,
  type SessionTarget,
} from './terminalRegistry';
import { useTerminalStore } from './terminalStore';

vi.mock('@xterm/xterm', async () => ({ Terminal: (await import('./heldTestKit')).FakeTerminal }));
vi.mock('@xterm/addon-fit', async () => ({ FitAddon: (await import('./heldTestKit')).FakeFit }));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));
// The chat's own start goes through the bridge, which is the chat view's to test.
vi.mock('@/features/claudeChat/reopenChat', () => ({ reopenChat: vi.fn(async () => []) }));

const view = sampleInstance('work');
let connection: MockConnection;
let target: SessionTarget;

const state = () => useTerminalStore.getState();
const hosts = () => connection.chatHosts.hosts.list();

/** Shows the tab's terminal, as its view does. */
function show(tabId: string): void {
  const container = document.createElement('div');
  document.body.append(container);
  mountTerminal(tabId, container, { fontSize: 13, theme: {}, screenReader: false });
}

/** Opens a chat tab the way its view does: a host first, then its `claude` held there. */
async function openChatTab(): Promise<string> {
  const tabId = state().openTab(view.instance.slot, 'claude', CWD, { chat: true });
  await prepareChatHost(tabId, target);
  show(tabId);
  connectTerminal(tabId, target, { kind: 'claude', cwd: CWD, args: [] });
  await vi.advanceTimersByTimeAsync(500);
  return tabId;
}

async function relaunch(kind: RelaunchKind) {
  const done = simulateRelaunch(kind, connection.client, new QueryClient());
  await vi.advanceTimersByTimeAsync(1500);
  await done;
  await restoreHeldTabs({
    client: connection.client,
    appVersion: connection.host.appVersion,
    instances: [view],
    targetFor: () => target,
  });
}

beforeEach(async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
  connection = createMockConnection({ live: false, latency: 0 });
  target = {
    client: connection.client,
    instance: ids.work,
    appVersion: connection.host.appVersion,
    openLink: () => {},
    copyText: () => {},
    copyFromLinux: () => {},
  };
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  for (const id of Object.keys(state().tabs)) disposeTerminal(id);
  state().closeAll();
  resetHostRestore();
  resetHostRecords();
  resetChatHosts();
  connection.dispose();
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe('reopening the app around the mock', () => {
  it('puts a chat tab back under its own id, its `claude` still running, its screen replayed', async () => {
    const tabId = await openChatTab();
    const [before] = hosts();
    expect(before).toMatchObject({ state: { kind: 'live' }, terminal: { hasViewer: true } });
    await relaunch('plain');
    expect(state().order[view.instance.slot]).toEqual([tabId]);
    expect(state().tabs[tabId]).toMatchObject({ phase: 'connecting', held: { kind: 'attaching' } });
    terminalLog.length = 0;
    await vi.waitFor(async () => {
      await vi.advanceTimersByTimeAsync(100);
      expect(state().tabs[tabId]).toMatchObject({ phase: 'ready', held: undefined });
    });
    expect(terminalLog[0]).toBe('reset');
    expect(terminalLog.some((entry) => entry.startsWith('write '))).toBe(true);
    const [after] = hosts();
    expect(after?.id).toBe(before?.id);
    expect(after?.terminal).toMatchObject({ state: { kind: 'running' }, hasViewer: true });
  });

  it.each([
    ['serviceRestarted', 'daemon_restarted'],
    ['accountStopped', 'instance_stopping'],
    ['idle', 'idle'],
    ['otherVersion', 'otherVersion'],
  ] as const)('after %s, shows the tab ended and starts nothing', async (kind, reason) => {
    const tabId = await openChatTab();
    await relaunch(kind);
    await vi.advanceTimersByTimeAsync(500);
    expect(state().tabs[tabId]).toMatchObject({ phase: 'exited', held: { kind: 'ended', reason } });
    expect(hosts().every((host) => !host.terminal?.hasViewer)).toBe(true);
  });

  it('ends a wait to update, as quitting the app does', async () => {
    const tabId = await openChatTab();
    waitForTurns('0.2.0', false, [{ tabId, slot: view.instance.slot, work: 'working' }]);
    expect(currentUpdateWait().kind).toBe('waiting');
    await relaunch('plain');
    expect(currentUpdateWait().kind).toBe('idle');
  });

  it('continues an ended tab in a new host that takes its record over', async () => {
    const tabId = await openChatTab();
    const [old] = hosts();
    await relaunch('serviceRestarted');
    const tab = state().tabs[tabId];
    if (!tab) throw new Error('the tab did not come back');
    show(tabId);
    await reopenChatTab(tab, target, { kind: 'claude', cwd: CWD });
    await vi.advanceTimersByTimeAsync(500);
    expect(reopenChat).toHaveBeenCalledTimes(1);
    const [now, ...others] = hosts();
    expect(others).toEqual([]);
    expect(now?.id).not.toBe(old?.id);
    expect(now?.record).toMatchObject({ v: 1, tab: { id: tabId } });
    expect(now?.terminal?.state).toEqual({ kind: 'running' });
    expect(chatHostOf(tabId)?.id).toBe(now?.id);
    expect(state().tabs[tabId]).toMatchObject({ phase: 'ready', held: undefined });
  });
});
