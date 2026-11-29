// The app quits and comes back around the chats the mock daemon holds, at each moment of a turn:
// what the conversation was doing comes back with it, through the seam `installChatHosting` puts
// in, and goes on from there.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { answerRequest } from '@/features/claudeChat/bridgeSession';
import { readDraft, setDraftText } from '@/features/claudeChat/draft/draftStore';
import {
  cards,
  chat,
  expectSameStart,
  pass,
  playHeldChats,
  replies,
  screenOf,
  tabOf,
  until,
  userTexts,
} from './heldChatPlay';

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

/** The tab is back on screen: its terminal live again and its conversation rebuilt. */
const back = (tabId: string) =>
  until(() => tabOf(tabId).phase === 'ready' && chat(tabId).phase === 'active');

const pending = (tabId: string) => cards(tabId).filter((card) => card.state === 'pending');

describe('a chat tab across a relaunch', () => {
  it(
    'comes back mid-reply, and the reply goes on to its end',
    async () => {
      const tabId = await app.openChat();
      expect(await app.say(tabId, '慢慢來')).toBe('sent');
      await pass(3000);
      expect(chat(tabId).isRunning).toBe(true);
      const before = chat(tabId).items;
      const screen = screenOf(tabId);

      await app.relaunch();
      await back(tabId);
      expectSameStart(before, chat(tabId).items);
      expect(screenOf(tabId).startsWith(screen)).toBe(true);
      expect(chat(tabId).isRunning).toBe(true);

      await until(() => !chat(tabId).isRunning);
      expect(replies(tabId)).toContain('42 個測試全部通過');
      expect(userTexts(tabId)).toEqual(['慢慢來']);
    },
    TIMEOUT,
  );

  it(
    'comes back with its card unanswered, and the turn goes on once it is answered',
    async () => {
      const tabId = await app.openChat();
      await app.say(tabId, '登入失敗');
      await until(() => pending(tabId).length === 1);
      const [card] = pending(tabId);

      await app.relaunch();
      await back(tabId);
      expect(pending(tabId).map((item) => item.id)).toEqual([card?.id]);
      expect(chat(tabId).isRunning).toBe(true);

      answerRequest(tabId, card?.id ?? '', 'allow');
      await until(() => !chat(tabId).isRunning);
      expect(cards(tabId).map((item) => item.state)).toEqual(['allowed']);
      expect(replies(tabId)).toContain('我先看看這個問題。');
      expect(
        chat(tabId).items.find((item) => item.kind === 'tool' && item.id === 'tool-test'),
      ).toMatchObject({ state: 'done' });

      // Answered, it stays answered through the next relaunch: the bridge's log says so.
      await app.relaunch();
      await back(tabId);
      expect(cards(tabId).map((item) => item.state)).toEqual(['allowed']);
    },
    TIMEOUT,
  );

  it(
    'keeps a message that waits behind the turn, and sends it once the turn ends',
    async () => {
      const tabId = await app.openChat();
      await app.say(tabId, '登入失敗');
      await until(() => pending(tabId).length === 1);
      expect(await app.say(tabId, '再跑一次測試')).toBe('queued');
      expect(chat(tabId).waiting.map((entry) => entry.text)).toEqual(['再跑一次測試']);

      await app.relaunch();
      await back(tabId);
      await until(() => chat(tabId).waiting.length === 1);
      expect(chat(tabId).waiting[0]).toMatchObject({ text: '再跑一次測試', state: 'waiting' });
      expect(readDraft(tabId).text).toBe('');

      answerRequest(tabId, pending(tabId)[0]?.id ?? '', 'allow');
      await until(() => userTexts(tabId).length === 2);
      expect(userTexts(tabId)).toEqual(['登入失敗', '再跑一次測試']);
      expect(chat(tabId).waiting).toEqual([]);
    },
    TIMEOUT,
  );

  it(
    'keeps what is written in the box, unsent',
    async () => {
      const tabId = await app.openChat();
      setDraftText(tabId, '還沒寫完的想法');
      await pass(100);

      await app.relaunch();
      await back(tabId);
      expect(readDraft(tabId).text).toBe('還沒寫完的想法');
      expect(userTexts(tabId)).toEqual([]);
    },
    TIMEOUT,
  );

  it(
    'comes back after its turn ended, in its mode, with its terminal as it was',
    async () => {
      const tabId = await app.openChat({ mode: 'acceptEdits' });
      expect(chat(tabId).mode).toBe('acceptEdits');
      await app.say(tabId, '登入失敗');
      await until(() => pending(tabId).length === 1);
      answerRequest(tabId, pending(tabId)[0]?.id ?? '', 'allow');
      await until(() => !chat(tabId).isRunning);
      await pass(2000);
      const before = chat(tabId).items;
      const screen = screenOf(tabId);

      await app.relaunch();
      await back(tabId);
      await pass(1000);
      expectSameStart(before, chat(tabId).items);
      expect(chat(tabId).items).toHaveLength(before.length);
      expect(chat(tabId).mode).toBe('acceptEdits');
      expect(tabOf(tabId).mode).toBe('acceptEdits');
      expect(screenOf(tabId).startsWith(screen)).toBe(true);
      expect(chat(tabId).isRunning).toBe(false);
      expect(chat(tabId).hasUnseenEnd).toBe(false);
    },
    TIMEOUT,
  );
});
