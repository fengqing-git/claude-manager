// What becomes of a held chat tab when it is not simply watched again: the background service
// restarted while the app was away, another window took it over, it was closed meanwhile, the
// connection broke, or the app went before its `claude` started. All on the mock, through the
// seam `installChatHosting` puts in.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { answerRequest } from '@/features/claudeChat/chatActions';
import { readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import { hostEndedOf } from '@/features/claudeChat/hostSeam';
import { detachDaemonPort } from '@/features/claudeChat/viewer/daemonAsk';
import { chatHostOf } from './chatHosts';
import {
  cards,
  chat,
  pass,
  playHeldChats,
  replies,
  screenOf,
  tabOf,
  terminal,
  until,
  userTexts,
} from './heldChatPlay';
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
  await app.say(tabId, '跑一下權限內的測試');
  await until(() => pending(tabId).length === 1);
  answerRequest(tabId, pending(tabId)[0]?.id ?? '', 'allow');
  await until(() => !chat(tabId).isRunning);
  await app.say(tabId, '再要一次權限');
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
      // What waits is the daemon's, kept with the conversation; the box keeps what was typed.
      expect(readDraft(tabId).text).toBe('想到的下一步');

      await app.carryOn(tabId);
      await back(tabId);
      await pass(1000);
      // A new host took the conversation up with a resume; the old one ended.
      const live = app.hosts().filter((host) => host.state.kind === 'live');
      expect(live).toHaveLength(1);
      expect(live[0]?.id).not.toBe(old?.id);
      expect(chatHostOf(tabId)?.id).toBe(live[0]?.id);
      // Where it went on, and when.
      expect(
        chat(tabId).items.find((item) => item.kind === 'notice' && item.code === 'host_ended'),
      ).toMatchObject({ detail: 'daemon_restarted', at: expect.any(Number) });
      expect(hostEndedOf(tabId)).toBeNull();
      expect(readDraft(tabId).text).toBe('想到的下一步');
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
      expect(app.hosts()[0]?.terminal).toMatchObject({
        state: { kind: 'running' },
        hasViewer: false,
      });

      await app.carryOn(tabId);
      await back(tabId);
      await pass(1000);
      // Its `claude` went on meanwhile, and this window watches it again.
      expect(app.hosts()[0]).toMatchObject({
        terminal: { state: { kind: 'running' }, hasViewer: true },
      });
      expect(screenOf(tabId).startsWith(screen)).toBe(true);
      expect(pending(tabId).map((item) => item.id)).toEqual([card?.id]);
      expect(chat(tabId).waiting.map((entry) => entry.text)).toEqual(['然後跑測試']);
      expect(readDraft(tabId).text).toBe('');

      answerRequest(tabId, card?.id ?? '', 'allow');
      await until(() => userTexts(tabId).length === 3);
      expect(userTexts(tabId)).toEqual(['跑一下權限內的測試', '再要一次權限', '然後跑測試']);
    },
    TIMEOUT,
  );

  it(
    'closed there, ends its host at once and never comes back',
    async () => {
      const tabId = await app.openChat();
      app.connection().chatHosts.hosts.takeOver();
      await pass(500);
      // Its `claude` goes on for the other window: nothing here waits for it to let go.
      expect(app.hosts()[0]?.terminal?.state).toEqual({ kind: 'running' });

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

describe('a held chat tab closed while a worktree is removed through its conversation', () => {
  it(
    'ends its host once the removal is done, and a relaunch never brings the tab back',
    async () => {
      const tabId = await app.openChat();
      // What removing its worktree does: the tab's questions go on, to answer after it is gone.
      const removal = detachDaemonPort(tabId);
      expect(removal).not.toBeNull();
      const ends: unknown[] = [];
      const client = app.connection().client;
      const call = client.call.bind(client);
      client.call = ((method: string, params: unknown) => {
        if (method === 'chatHost.end') ends.push(params);
        return call(method as never, params as never);
      }) as typeof client.call;
      closeTab(tabId);
      await pass(500);
      expect(ends).toEqual([]);
      expect(app.hosts()[0]?.record).toMatchObject({ tab: { id: tabId, isClosing: true } });
      removal?.close();
      await pass(100);
      expect(ends).toHaveLength(1);

      await app.relaunch();
      await pass(500);
      expect(terminal().tabs[tabId]).toBeUndefined();
      expect(app.hosts().filter((host) => host.state.kind === 'live')).toEqual([]);
    },
    TIMEOUT,
  );
});

describe('a held chat tab in a window that stays', () => {
  it(
    'watches its conversation again once a broken connection comes back',
    async () => {
      const tabId = await busyChat();
      const [card] = pending(tabId);

      await app.breakConnection();
      await back(tabId);
      await pass(1000);
      expect(app.hosts()[0]?.terminal).toMatchObject({
        state: { kind: 'running' },
        hasViewer: true,
      });
      expect(pending(tabId).map((item) => item.id)).toEqual([card?.id]);
      expect(chat(tabId).waiting.map((entry) => entry.text)).toEqual(['然後跑測試']);

      answerRequest(tabId, card?.id ?? '', 'allow');
      await until(() => userTexts(tabId).length === 3);
      expect(replies(tabId)).toContain('14 個全部通過');
    },
    TIMEOUT,
  );
});
