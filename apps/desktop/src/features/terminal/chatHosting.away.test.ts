// What becomes of a held chat tab when it is not simply watched again: the background service
// restarted while the app was away, another window took it over, it was closed meanwhile, the
// connection broke, or the app went before its `claude` started. All on the mock, through the
// seam `installChatHosting` puts in.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { answerRequest, detachBridge, startChatBridge } from '@/features/claudeChat/bridgeSession';
import { readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { hostEndedOf } from '@/features/claudeChat/hostSeam';
import { ids } from '@/ipc/mock/fixtures';
import { chatHostOf } from './chatHosts';
import {
  CWD,
  cards,
  chat,
  pass,
  picture,
  playHeldChats,
  replies,
  SLOT,
  screenOf,
  settle,
  tabOf,
  terminal,
  until,
  userTexts,
} from './heldChatPlay';
import { prepareChatHost } from './hostStart';
import { closeTab } from './tabActions';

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

const app = playHeldChats();
const TIMEOUT = 60_000;

beforeEach(() => app.setUp());
afterEach(() => app.tearDown());

const back = (tabId: string) =>
  until(() => tabOf(tabId).phase === 'ready' && chat(tabId).phase === 'active');
const pending = (tabId: string) => cards(tabId).filter((card) => card.state === 'pending');

/** A turn that ended, then one that waits on its card, with a message behind it. */
async function busyChat(): Promise<string> {
  const tabId = await app.openChat();
  await app.say(tabId, '登入失敗');
  await until(() => pending(tabId).length === 1);
  answerRequest(tabId, pending(tabId)[0]?.id ?? '', 'allow');
  await until(() => !chat(tabId).isRunning);
  await app.say(tabId, '再看一次登入');
  await until(() => pending(tabId).length === 1);
  expect(await app.say(tabId, '然後跑測試')).toBe('queued');
  return tabId;
}

describe('a held chat tab whose conversation stopped while the app was away', () => {
  it(
    'comes back interrupted, says why, and carries on through Continue',
    async () => {
      const tabId = await busyChat();
      setDraftText(tabId, '想到的下一步');
      await pass(100);
      const [old] = app.hosts();

      await app.relaunch('serviceRestarted');
      await pass(500);
      expect(tabOf(tabId)).toMatchObject({
        phase: 'exited',
        held: { kind: 'ended', reason: 'daemon_restarted' },
      });
      // The status bar says what the chat view says, and nothing starts by itself.
      expect(hostEndedOf(tabId)).toBe('daemon_restarted');
      expect(app.hosts().map((host) => host.state)).toEqual([
        { kind: 'ended', endedBy: 'daemon_restarted' },
      ]);
      // What waited can no longer wait: it is back in the box with what was written there.
      expect(readDraft(tabId).text).toBe('然後跑測試\n\n想到的下一步');

      await app.carryOn(tabId);
      await back(tabId);
      await until(() => chat(tabId).isLoadingHistory === false);
      await pass(1000);
      // A new host took the record over; the old one ended, and `claude` went on with a resume.
      const hosts = app.hosts();
      expect(hosts).toHaveLength(1);
      expect(hosts[0]?.id).not.toBe(old?.id);
      expect(chatHostOf(tabId)?.id).toBe(hosts[0]?.id);
      expect(userTexts(tabId)).toEqual(['登入失敗']);
      // Where it went on, and when.
      expect(
        chat(tabId).items.find((item) => item.kind === 'notice' && item.code === 'host_ended'),
      ).toMatchObject({ detail: 'daemon_restarted', at: expect.any(Number) });
      expect(hostEndedOf(tabId)).toBeNull();
      expect(readDraft(tabId).text).toBe('然後跑測試\n\n想到的下一步');
    },
    TIMEOUT,
  );

  it(
    'keeps a waiting message’s picture through Continue into a new host',
    async () => {
      const tabId = await app.openChat();
      await app.say(tabId, '登入失敗');
      await until(() => pending(tabId).length === 1);
      expect(await app.say(tabId, '看這張圖', [picture()])).toBe('queued');
      await pass(500);

      await app.relaunch('serviceRestarted');
      // Continue at once: the picture is still on its way back from the host that ended.
      await app.carryOn(tabId);
      await back(tabId);
      await pass(1000);
      expect(readDraft(tabId)).toMatchObject({ text: '看這張圖', images: [expect.anything()] });
      expect(app.hosts()).toHaveLength(1);
    },
    TIMEOUT,
  );
});

describe('a held chat tab another window took over', () => {
  it(
    'is taken back: its terminal and its conversation watched again, nothing doubled',
    async () => {
      const tabId = await busyChat();
      const [card] = pending(tabId);
      const screen = screenOf(tabId);

      app.connection().chatHosts.hosts.takeOver();
      await pass(500);
      expect(tabOf(tabId)).toMatchObject({ phase: 'exited', held: { kind: 'takenOver' } });
      expect(app.hosts()[0]?.bridge).toMatchObject({
        state: { kind: 'running' },
        hasViewer: false,
      });

      await app.carryOn(tabId);
      await back(tabId);
      await pass(1000);
      // Both programs went on meanwhile, and this window watches both again.
      expect(app.hosts()[0]).toMatchObject({
        terminal: { state: { kind: 'running' }, hasViewer: true },
        bridge: { state: { kind: 'running' }, hasViewer: true },
      });
      expect(screenOf(tabId).startsWith(screen)).toBe(true);
      expect(pending(tabId).map((item) => item.id)).toEqual([card?.id]);
      expect(chat(tabId).waiting.map((entry) => entry.text)).toEqual(['然後跑測試']);
      expect(readDraft(tabId).text).toBe('');

      answerRequest(tabId, card?.id ?? '', 'allow');
      await until(() => userTexts(tabId).length === 3);
      expect(userTexts(tabId)).toEqual(['登入失敗', '再看一次登入', '然後跑測試']);
    },
    TIMEOUT,
  );

  it(
    'closed there, ends its host at once and never comes back',
    async () => {
      const tabId = await app.openChat();
      app.connection().chatHosts.hosts.takeOver();
      await pass(500);
      // Its bridge goes on for the other window: nothing here waits for it to let go.
      expect(app.hosts()[0]?.bridge?.state).toEqual({ kind: 'running' });

      closeTab(tabId);
      await pass(500);
      expect(app.hosts()).toEqual([]);

      await app.relaunch();
      await pass(500);
      expect(terminal().tabs[tabId]).toBeUndefined();
    },
    TIMEOUT,
  );
});

describe('a held chat tab closed while its bridge is let go to remove a worktree', () => {
  it(
    'waits for the bridge, and a relaunch meanwhile ends it rather than bring the tab back',
    async () => {
      const tabId = await app.openChat();
      // What removing its worktree does: the bridge leaves the tab, to answer after it is gone.
      const removal = detachBridge(tabId);
      expect(removal).not.toBeNull();
      closeTab(tabId);
      await pass(500);
      const [closing] = app.hosts();
      expect(closing?.bridge?.state).toEqual({ kind: 'running' });
      expect(closing?.record).toMatchObject({ tab: { id: tabId, isClosing: true } });

      await app.relaunch();
      await pass(500);
      expect(terminal().tabs[tabId]).toBeUndefined();
      expect(app.hosts()).toEqual([]);
    },
    TIMEOUT,
  );
});

describe('a held chat tab in a window that stays', () => {
  it(
    'watches its bridge again once a broken connection comes back',
    async () => {
      const tabId = await busyChat();
      const [card] = pending(tabId);

      await app.breakConnection();
      await back(tabId);
      await pass(1000);
      expect(app.hosts()[0]?.bridge).toMatchObject({ state: { kind: 'running' }, hasViewer: true });
      expect(pending(tabId).map((item) => item.id)).toEqual([card?.id]);
      expect(chat(tabId).waiting.map((entry) => entry.text)).toEqual(['然後跑測試']);

      answerRequest(tabId, card?.id ?? '', 'allow');
      await until(() => userTexts(tabId).length === 3);
      expect(replies(tabId)).toContain('我先看看這個問題。');
    },
    TIMEOUT,
  );

  it(
    'starts the `claude` the app went before starting, from its bridge that went on',
    async () => {
      const tabId = terminal().openTab(SLOT, 'claude', CWD, { chat: true });
      const target = app.target();
      await settle(prepareChatHost(tabId, target));
      void startChatBridge(tabId, { client: target.client, instance: ids.work }, CWD);
      await until(() => app.hosts()[0]?.bridge?.state.kind === 'running');
      await pass(1000);
      expect(app.hosts()[0]?.terminal).toBeNull();

      await app.relaunch();
      await back(tabId);
      expect(app.hosts()[0]?.terminal?.state).toEqual({ kind: 'running' });
      expect(await app.say(tabId, '你好')).toBe('sent');
      await until(() => pending(tabId).length === 1);
    },
    TIMEOUT,
  );
});
