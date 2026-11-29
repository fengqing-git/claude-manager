// A sub-session across a relaunch on the mock: it comes back under its conversation, and a report
// that waited for the conversation to be free goes once it is, after the app came back, once.
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { setDraftText } from '@/features/claudeChat/draft/draftStore';
import { startAsked } from '@/features/claudeChat/subSession/subSessionActions';
import { REPORT_HEAD } from '@/features/claudeChat/subSession/subSessionModel';
import { SUB_SESSION_TASK, SUB_SESSION_WORDS } from '@/ipc/mock/scripts/chatSubSessions';
import {
  cards,
  chat,
  pass,
  playHeldChats,
  tabOf,
  terminal,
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

beforeEach(() => app.setUp());
afterEach(() => app.tearDown());

const reports = (tabId: string) => userTexts(tabId).filter((text) => text.startsWith(REPORT_HEAD));
const childOf = (tabId: string) =>
  Object.values(terminal().tabs).find((tab) => tab.parent === tabId);

it('comes back under its conversation, and its waiting report goes once, after', async () => {
  const parent = await app.openChat();
  await app.say(parent, SUB_SESSION_WORDS.card);
  await until(() => cards(parent).some((card) => card.state === 'pending'));
  startAsked(parent, cards(parent).find((card) => card.state === 'pending')?.id ?? '');
  const child = childOf(parent);
  if (!child) throw new Error('no sub-session opened');
  // The parent is being written in: the report waits for its box to be free.
  setDraftText(parent, '先等一下');
  app.mountViews();
  await until(() => userTexts(child.id).some((text) => text.startsWith(SUB_SESSION_TASK.title)));
  await until(() => !chat(child.id).isRunning && chat(child.id).items.length > 2);
  await pass(3000);
  expect(reports(parent)).toEqual([]);

  await app.relaunch();
  await until(() => tabOf(parent).phase === 'ready' && tabOf(child.id).phase === 'ready');
  await until(() => chat(parent).phase === 'active' && chat(child.id).phase === 'active');
  expect(tabOf(child.id).parent).toBe(parent);
  await pass(3000);
  expect(reports(parent)).toEqual([]);

  setDraftText(parent, '');
  await until(() => reports(parent).length > 0);
  await pass(5000);
  expect(reports(parent)).toHaveLength(1);
  expect(reports(parent)[0]).toContain(`"${SUB_SESSION_TASK.title}"`);
}, 60_000);
