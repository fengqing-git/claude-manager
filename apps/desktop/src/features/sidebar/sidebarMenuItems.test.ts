import { describe, expect, it } from 'vitest';
import {
  type ConversationFacts,
  conversationGroups,
  type MenuEntry,
  projectGroups,
} from './sidebarMenuItems';

const SESSION = '00000000-0000-4000-8000-000000000001';

const facts = (patch: Partial<ConversationFacts> = {}): ConversationFacts => ({
  isClaude: true,
  isSubSession: false,
  session: SESSION,
  hasTranscript: true,
  isPinned: false,
  tab: null,
  hasOpenSubSessions: false,
  tabCount: 2,
  isAccountRunning: true,
  isLinuxOnly: false,
  desktop: 'none',
  ...patch,
});

const names = <A extends string>(groups: MenuEntry<A>[][]) =>
  groups.map((group) =>
    group.map(({ action, isDisabled }) => (isDisabled ? `(${action})` : action)),
  );

describe('a conversation’s menu', () => {
  it('continues one that is not running, and has no tab to close', () => {
    expect(names(conversationGroups(facts()))).toEqual([
      ['rename', 'pin'],
      ['continue', 'duplicate'],
      ['reveal', 'copyPath', 'copySession'],
      ['delete'],
    ]);
  });

  it('goes on in Claude Desktop beside going on here, greyed out while that can’t be', () => {
    const continuing = (patch: Partial<ConversationFacts>) =>
      names(conversationGroups(facts(patch)))[1];
    expect(continuing({ desktop: 'ready' })).toEqual([
      'continue',
      'continueInDesktop',
      'duplicate',
    ]);
    expect(continuing({ desktop: 'blocked', tab: 'live' })).toEqual([
      '(continueInDesktop)',
      'duplicate',
    ]);
    // Nothing was said in it yet: there is no record to hand over.
    expect(
      names(conversationGroups(facts({ desktop: 'ready', tab: 'live', hasTranscript: false }))),
    ).not.toContainEqual(expect.arrayContaining(['continueInDesktop']));
  });

  it('takes an ended tab up again and closes tabs where there are some', () => {
    expect(
      names(conversationGroups(facts({ tab: 'ended', isPinned: true, hasOpenSubSessions: true }))),
    ).toEqual([
      ['rename', 'unpin'],
      ['resume', 'duplicate'],
      ['reveal', 'copyPath', 'copySession'],
      ['close', 'closeWithSubSessions', 'closeOthers'],
      ['delete'],
    ]);
  });

  it('waits for the account to delete, and for the session to be known to name or pin', () => {
    expect(
      names(
        conversationGroups(
          facts({ tab: 'live', session: null, hasTranscript: false, tabCount: 1 }),
        ),
      ),
    ).toEqual([
      ['(rename)', '(pin)'],
      ['reveal', 'copyPath'],
      ['close', '(closeOthers)'],
    ]);
    expect(names(conversationGroups(facts({ isAccountRunning: false }))).at(-1)).toEqual([
      '(delete)',
    ]);
  });

  it('leaves a sub-session unpinned, and Finder out for one kept only in Linux', () => {
    const groups = names(conversationGroups(facts({ isSubSession: true, isLinuxOnly: true })));
    expect(groups[0]).toEqual(['rename']);
    expect(groups[2]).toEqual(['copyPath', 'copySession']);
  });

  it('gives a shell only its folder and its tab', () => {
    expect(
      names(conversationGroups(facts({ isClaude: false, session: null, tab: 'live' }))),
    ).toEqual([
      ['reveal', 'copyPath'],
      ['close', 'closeOthers'],
    ]);
  });
});

describe('a project’s menu', () => {
  it('starts conversations there, and moves it among the others', () => {
    expect(
      names(
        projectGroups({
          isLinuxOnly: false,
          position: 0,
          total: 3,
          isArranged: true,
          isSearching: false,
        }),
      ),
    ).toEqual([
      ['newConversation', 'newShell'],
      ['reveal', 'copyPath'],
      ['(moveUp)', 'moveDown', 'resetOrder'],
    ]);
  });

  it('starts nothing in a folder only Linux has, and does not move while searching', () => {
    expect(
      names(
        projectGroups({
          isLinuxOnly: true,
          position: 1,
          total: 3,
          isArranged: false,
          isSearching: true,
        }),
      ),
    ).toEqual([['(newConversation)', '(newShell)'], ['copyPath'], ['(moveUp)', '(moveDown)']]);
  });
});
