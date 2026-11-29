import { describe, expect, it } from 'vitest';
import type { ConversationLabels } from '@/ipc/types';
import { chooseTitle, type TitleSources } from './conversationLabel';
import { pinRanks, sessionOf, withLabel } from './conversationLabels';

const none: TitleSources = { custom: null, cli: null, given: null, said: null, wasPasted: false };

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
