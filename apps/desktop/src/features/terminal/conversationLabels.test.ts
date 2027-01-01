import { describe, expect, it } from 'vitest';
import type { ConversationLabels, IndexedConversation } from '@/ipc/types';
import { chooseTitle, type TitleFacts, type TitleSources, titleSources } from './conversationLabel';
import { indexedFor, pinRanks, sessionOf, withLabel } from './conversationLabels';

const none: TitleSources = { custom: null, cli: null, given: null, said: null, wasPasted: false };

function indexed(patch: Partial<IndexedConversation> = {}): IndexedConversation {
  return {
    session: 's',
    project: '/work',
    cwd: '/work',
    isTitleCustom: false,
    isPasteOnly: false,
    updatedAt: '2026-11-17T12:00:00.000Z',
    isOpen: false,
    isHeadless: false,
    ...patch,
  };
}

describe('a conversation’s title', () => {
  const cases: readonly [string, Partial<TitleSources>, string | null][] = [
    [
      'the person’s own wins over everything',
      { custom: '我的名字', given: 'g', said: 's' },
      '我的名字',
    ],
    [
      'one given with /rename comes next',
      { cli: { title: '/rename 的', isCustom: true }, given: 'g', said: 's' },
      '/rename 的',
    ],
    [
      'a sub-session’s given title beats one Claude Code made up',
      { cli: { title: 'made up', isCustom: false }, given: '子任務', said: 's' },
      '子任務',
    ],
    [
      'one Claude Code made up beats the first message',
      { cli: { title: '整理付款流程', isCustom: false }, said: '幫我看' },
      '整理付款流程',
    ],
    ['the first message', { said: '修正登入錯誤' }, '修正登入錯誤'],
    ['a paste without words', { wasPasted: true }, '貼上的內容'],
    ['nothing names it yet: the folder will', {}, null],
  ];
  it.each(cases)('%s', (_, sources, title) => {
    expect(chooseTitle({ ...none, ...sources }, '貼上的內容')).toBe(title);
  });
});

describe('where a title is taken from', () => {
  const unknown: TitleFacts = {
    custom: null,
    chat: undefined,
    indexed: null,
    tabTitle: null,
    linkTitle: null,
  };
  const chat = { cli: null, said: '中間的一句', wasPasted: false };

  it('has the list’s first message before the first its chat has read', () => {
    const said = (prompt?: string) =>
      titleSources({ ...unknown, chat, indexed: indexed({ prompt }) }).said;
    expect(said('第一句')).toBe('第一句');
    // Without words of the person's own there, the chat's serve as before.
    for (const prompt of [undefined, '', '[Message from plugin “Weather”, not from']) {
      expect(said(prompt)).toBe('中間的一句');
    }
    expect(titleSources({ ...unknown, chat }).said).toBe('中間的一句');
  });

  it('has the list’s titles where the tab and its chat have none', () => {
    const listed = indexed({ title: '整理付款流程', isTitleCustom: true, givenTitle: '子任務' });
    expect(titleSources({ ...unknown, indexed: { ...listed, isPasteOnly: true } })).toEqual({
      custom: null,
      cli: { title: '整理付款流程', isCustom: true },
      given: '子任務',
      said: null,
      wasPasted: true,
    });
    const cli = { title: '聊天裡的', isCustom: false };
    const facts = { ...unknown, chat: { ...chat, cli }, indexed: listed };
    expect(titleSources(facts)).toMatchObject({ cli, given: '子任務' });
  });

  it('has the title a sub-session was given from the list, else its tab, else its link', () => {
    const older = { ...unknown, tabTitle: '分頁的', linkTitle: '連結的' };
    const listed = indexed({ givenTitle: '新的' });
    expect(titleSources({ ...older, indexed: listed }).given).toBe('新的');
    expect(titleSources({ ...older, indexed: indexed({}) }).given).toBe('分頁的');
    expect(titleSources({ ...older, tabTitle: null }).given).toBe('連結的');
  });
});

describe('the list’s entry that names a tab’s conversation', () => {
  const entries = new Map(['own', 'original'].map((id) => [id, indexed({ session: id })]));
  const find = (session: string) => entries.get(session);

  it('is the original’s for a copy nothing was said in, until it has one of its own', () => {
    const copy = { resume: 'original', fork: true };
    expect(indexedFor(copy, null, find)?.session).toBe('original');
    // Its new id says nothing to the list before something is said in it.
    expect(indexedFor(copy, 'new', find)?.session).toBe('original');
    expect(indexedFor(copy, 'own', find)?.session).toBe('own');
  });

  it('is only its own for any other', () => {
    expect(indexedFor({ resume: 'original' }, 'original', find)?.session).toBe('original');
    // After a `/clear` it is another conversation than the one the tab took up.
    expect(indexedFor({ resume: 'original' }, 'new', find)).toBeNull();
    expect(indexedFor({}, null, find)).toBeNull();
    expect(indexedFor(null, null, find)).toBeNull();
  });
});

describe('labels changed on screen before the daemon answers', () => {
  const base: ConversationLabels = {
    instance: 'i',
    labels: [
      { session: 'a', pinned: true },
      { session: 'b', title: 'B', pinned: false },
    ],
  };

  it('pins after those pinned before, and unpins to the head of the rest', () => {
    const pinned = withLabel(base, 'c', (label) => ({ ...label, pinned: true }));
    expect(pinned.labels.map((label) => label.session)).toEqual(['a', 'c', 'b']);
    expect([...pinRanks(pinned.labels)]).toEqual([
      ['a', 0],
      ['c', 1],
    ]);
    // Nothing else kept of `a`: it goes. A titled one stays, at the head of the unpinned.
    const unpinned = withLabel(pinned, 'a', (label) => ({ ...label, pinned: false }));
    expect(unpinned.labels.map((label) => label.session)).toEqual(['c', 'b']);
    const titled = withLabel(
      withLabel(pinned, 'c', (label) => ({ ...label, title: 'C' })),
      'c',
      (label) => ({ ...label, pinned: false }),
    );
    expect(titled.labels.map((label) => label.session)).toEqual(['a', 'c', 'b']);
  });

  it('drops a label left with nothing, and renames in place', () => {
    const cleared = withLabel(base, 'b', ({ title: _gone, ...label }) => label);
    expect(cleared.labels.map((label) => label.session)).toEqual(['a']);
    const renamed = withLabel(base, 'b', (label) => ({ ...label, title: 'New' }));
    expect(renamed.labels[1]).toEqual({ session: 'b', title: 'New', pinned: false });
  });
});

describe('the session a tab holds', () => {
  it('is what its claude said, else the one it resumed, never a fork’s source', () => {
    expect(sessionOf({ resume: 'r' }, { sessionId: 's' })).toBe('s');
    expect(sessionOf({ resume: 'r' }, undefined)).toBe('r');
    expect(sessionOf({ resume: 'r', fork: true }, { sessionId: null })).toBeNull();
    expect(sessionOf({}, undefined)).toBeNull();
  });
});
