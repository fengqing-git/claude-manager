import { describe, expect, it } from 'vitest';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import type { IndexedConversation } from '@/ipc/types';
import { type ChatFacts, rowTitles } from './rowTitles';
import { buildSidebarTree, type OpenTab, tabKey } from './sidebarTree';

const APP = '/Users/me/Developer/app';
const ORIGINAL = '00000000-0000-4000-8000-000000000001';
const STAND_IN = '00000000-0000-4000-8000-000000000002';

function conversation(patch: Partial<IndexedConversation> = {}): IndexedConversation {
  return {
    session: ORIGINAL,
    project: APP,
    cwd: APP,
    isTitleCustom: false,
    isPasteOnly: false,
    updatedAt: '2026-11-17T12:00:00.000Z',
    isOpen: false,
    isHeadless: false,
    ...patch,
  };
}

function tab(patch: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: 'tab',
    slot: 1,
    kind: 'claude',
    cwd: APP,
    chat: true,
    title: 'app',
    phase: 'ready',
    exitCode: null,
    endedByStop: false,
    error: null,
    ...patch,
  };
}

function titlesOf(
  conversations: readonly IndexedConversation[],
  open: OpenTab,
  facts?: Partial<ChatFacts>,
) {
  const tree = buildSidebarTree({
    tabs: [open],
    conversations,
    projects: [],
    links: new Map(),
    pins: new Map(),
  });
  const chat = { session: open.session, said: null, wasPasted: false, cli: null, ...facts };
  return rowTitles(tree, {
    factsByTab: new Map([[open.tab.id, chat]]),
    indexedBySession: new Map(conversations.map((each) => [each.session, each])),
    labels: new Map(),
    givenTitles: {},
    links: {},
    isHere: () => false,
    words: {
      pasted: '貼上的內容',
      thisComputer: '這臺電腦',
      newConversation: '新對話',
      shell: 'Shell',
    },
  });
}

describe('the title of a copy nothing was said in yet', () => {
  const copy = tab({ resume: ORIGINAL, fork: true });

  it.each([
    ['its title', conversation({ title: '首頁載入速度', prompt: '首頁要 3 秒' }), '首頁載入速度'],
    ['its first message', conversation({ prompt: '首頁要 3 秒' }), '首頁要 3 秒'],
  ])('is the original’s, as when it was made: %s', (_, original, title) => {
    // Put back after the app came back, it has no session; later one the list does not know.
    const back = titlesOf([original], { tab: copy, session: null });
    expect(back.get(tabKey('tab'))).toMatchObject({ title, isNamed: true });
    expect(titlesOf([original], { tab: copy, session: STAND_IN }).get(STAND_IN)?.title).toBe(title);
    expect(back.get(ORIGINAL)?.title).toBe(title);
  });

  it('leaves a new conversation called one', () => {
    const titles = titlesOf([conversation({ title: '首頁載入速度' })], {
      tab: tab(),
      session: null,
    });
    expect(titles.get(tabKey('tab'))).toMatchObject({ title: '新對話', isNamed: false });
  });
});

describe('the title of a conversation without one', () => {
  const open = { tab: tab({ resume: ORIGINAL }), session: ORIGINAL };
  const facts = { said: '那先拆成兩步' };

  it('is its first message, not the first in the pages its chat has read', () => {
    const titles = titlesOf([conversation({ prompt: '付款流程太亂了' })], open, facts);
    expect(titles.get(ORIGINAL)?.title).toBe('付款流程太亂了');
  });

  it('is the chat’s while the list has none', () => {
    expect(titlesOf([conversation()], open, facts).get(ORIGINAL)?.title).toBe('那先拆成兩步');
    expect(titlesOf([], open, facts).get(ORIGINAL)?.title).toBe('那先拆成兩步');
  });
});
