// What keeps sub-sessions in hand, played on the mock through the app's own flows: only the
// person's own message lets a start go without a card, and only in a conversation of theirs; a
// sub-session never gets more leeway or another folder than its parent; an account's sub-sessions
// are capped and so is how fast Claude asks for them; and a parent hears when one can no longer be
// reached.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ids } from '@/ipc/mock/fixtures';
import { SUB_SESSION_TASK, SUB_SESSION_WORDS } from '@/ipc/mock/scripts/chatSubSessions';
import { forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { rememberFolderPrefs, useFolderPrefs } from '../prefs/folderPrefs';
import { post } from './courier';
import { askedRequest, followSubSessionEvent, takeStartRequest } from './subSessionActions';
import { MAX_ACCOUNT_SUB_SESSIONS, MAX_STARTS, REPORT_HEAD } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';
import {
  CWD,
  chat,
  childOf,
  type PlayedTerminal,
  pass,
  playSubSessions,
  replies,
  SLOT,
  startCard,
  terminal,
  userTexts,
} from './subSessionTestPlay';

const terminals = vi.hoisted(() => new Map<string, PlayedTerminal>());

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal(tabId: string) {
    forgetChat(tabId);
    const entry = terminals.get(tabId);
    terminals.delete(tabId);
    entry?.close();
  },
  readTerminalTail: (tabId: string, rows: number) =>
    (terminals.get(tabId)?.output ?? '').split('\n').slice(-rows).join('\n'),
  inputTerminal: (tabId: string, data: string) => terminals.get(tabId)?.write(data),
}));

const play = playSubSessions(terminals);
const { connect, openParent, say } = play;

const ASKED = { ...SUB_SESSION_TASK, worktree: false, folder: null, isAsked: true };
const childrenOf = (tabId: string) =>
  Object.values(terminal().tabs).filter((tab) => tab.parent === tabId);
const refusalOf = (tabId: string, itemId: string) =>
  useSubSessionStore.getState().records[`${tabId}/${itemId}`]?.refusal ?? null;
const personSays = (tabId: string, text: string) =>
  followSubSessionEvent(tabId, { kind: 'user', text, origin: 'composer', images: 0 });
const turnEnds = (tabId: string) =>
  followSubSessionEvent(tabId, { kind: 'turn_end', turn: 't', reason: 'answer', detail: '' });

beforeEach(() => play.setUp());
afterEach(async () => {
  await play.tearDown();
  useFolderPrefs.setState({ folders: {} });
});

describe('a start without a card', () => {
  it('goes once for the message the person sent, and any other start that turn asks', async () => {
    const parent = await openParent();
    personSays(parent, 'Split the login fix and the docs off.');
    takeStartRequest(parent, 'a', ASKED);
    takeStartRequest(parent, 'b', { ...ASKED, title: 'Docs' });
    expect(childrenOf(parent)).toHaveLength(1);
    expect(askedRequest(parent, 'request-b')?.title).toBe('Docs');
    // What the message allowed ends with its turn.
    personSays(parent, 'And the tests.');
    turnEnds(parent);
    takeStartRequest(parent, 'c', ASKED);
    expect(askedRequest(parent, 'request-c')).not.toBeNull();
    expect(childrenOf(parent)).toHaveLength(1);
  });

  it('never goes from a message the app passed on', async () => {
    const parent = await openParent();
    // As a sub-session's words would reach it: through the box, but not from the person.
    post(parent, { kind: 'message', text: SUB_SESSION_WORDS.asked });
    await pass(2000);
    expect(userTexts(parent)).toEqual([SUB_SESSION_WORDS.asked]);
    expect(startCard(parent)?.state).toBe('pending');
    expect(childOf(parent)).toBeUndefined();
  });

  it('never goes in a sub-session, even for the person’s own words there', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await connect(child.id);
    await pass(4000);

    await say(child.id, SUB_SESSION_WORDS.asked);
    expect(startCard(child.id)?.state).toBe('pending');
    expect(childOf(child.id)).toBeUndefined();
  });
});

describe('a sub-session', () => {
  it('starts in its parent’s mode, never in one its folder remembers', async () => {
    const parent = await openParent('default');
    rememberFolderPrefs(ids.work, CWD, { mode: 'auto' });
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    expect(child.mode).toBe('default');
    await connect(child.id);
    expect(chat(child.id).mode).toBe('default');

    useChatStore.getState().setMode(parent, 'acceptEdits');
    await pass(4000);
    await say(parent, SUB_SESSION_WORDS.asked);
    expect(childrenOf(parent).at(-1)?.mode).toBe('acceptEdits');
  });

  it('works where its parent works now, as in a worktree the parent moved into', async () => {
    const parent = await openParent();
    const worktree = `${CWD}/.claude/worktrees/fix-login`;
    useChatStore
      .getState()
      .receive(parent, { type: 'event', event: { kind: 'cwd', cwd: worktree } });
    await say(parent, SUB_SESSION_WORDS.asked);
    expect(childOf(parent)?.cwd).toBe(worktree);
  });

  it('is refused where its parent says it works but may not start one', async () => {
    const parent = await openParent();
    useChatStore.getState().receive(parent, { type: 'event', event: { kind: 'cwd', cwd: '/etc' } });
    await say(parent, SUB_SESSION_WORDS.asked);
    const card = startCard(parent);
    expect(card?.state).toBe('denied');
    expect(refusalOf(parent, card?.id ?? '')).toBe('folder');
    expect(childOf(parent)).toBeUndefined();
  });
});

describe('an account’s sub-sessions', () => {
  it('are capped however they nest, with the reason told', async () => {
    const parent = await openParent();
    const others = [
      terminal().openTab(SLOT, 'claude', CWD),
      terminal().openTab(SLOT, 'claude', CWD),
    ];
    for (let index = 0; index < MAX_ACCOUNT_SUB_SESSIONS; index += 1) {
      terminal().openTab(SLOT, 'claude', CWD, { parent: others[index % 2], isBackground: true });
    }
    await say(parent, SUB_SESSION_WORDS.asked);
    const card = startCard(parent);
    expect(card?.state).toBe('denied');
    expect(refusalOf(parent, card?.id ?? '')).toBe('account');
    expect(replies(parent)).toContain(`already has ${MAX_ACCOUNT_SUB_SESSIONS} sub-sessions open`);
  });

  it('are asked for a few at a time, carded or not', async () => {
    const parent = await openParent();
    for (let index = 0; index < MAX_STARTS; index += 1) {
      takeStartRequest(parent, `r${index}`, { ...ASKED, isAsked: false });
    }
    takeStartRequest(parent, 'flood', { ...ASKED, isAsked: false });
    expect(askedRequest(parent, `request-r${MAX_STARTS - 1}`)).not.toBeNull();
    expect(askedRequest(parent, 'request-flood')).toBeNull();
    expect(refusalOf(parent, 'request-flood')).toBe('rate');
  });
});

describe('a sub-session that falls back to a plain terminal', () => {
  it('is told to its parent, and takes no message from it', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    useChatStore.getState().begin(child.id);
    useChatStore.getState().fallBack(child.id, 'bridge_failed');
    await pass(2000);
    const report = userTexts(parent).find((text) => text.startsWith(REPORT_HEAD)) ?? '';
    expect(report).toContain(
      `(id ${child.newSession}) fell back to a plain terminal before its task could go in`,
    );

    await pass(1000);
    await say(parent, SUB_SESSION_WORDS.message);
    await pass(1000);
    expect(replies(parent)).toContain('fell back to a plain terminal and takes no messages');
  });
});
