// What keeps sub-sessions in hand, played on a stand-in for the daemon through the app's own
// flows: only the person's own message lets a start go without a card, and only in a conversation
// of theirs; a sub-session never gets more leeway or another folder than its parent; an account's
// sub-sessions are capped and so is how fast Claude asks for them; and a parent hears when one can
// no longer be reached.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetChat } from '../chatTabs';
import { rememberFolderPrefs, useFolderPrefs } from '../prefs/folderPrefs';
import { INSTANCE } from '../viewer/fixtures/daemonLog';
import { post } from './courier';
import { askedRequest, followSubSessionEvent, takeStartRequest } from './subSessionActions';
import { MAX_ACCOUNT_SUB_SESSIONS, MAX_STARTS, REPORT_HEAD } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';
import {
  CWD,
  childOf,
  childrenOf,
  pass,
  playSubSessions,
  SLOT,
  startCard,
  terminal,
  userTexts,
} from './subSessionTestPlay';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => forgetChat(tabId),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  terminalSizeOf: () => null,
}));

const play = playSubSessions();
const { connect, openParent, say, askStart, endTurn } = play;

const TASK = { title: 'Docs', prompt: 'Write the docs.', worktree: false, folder: null };
const ASKED = { ...TASK, isAsked: true };
const WORDS = 'Split the docs off into a sub-session.';

const refusalOf = (tabId: string, itemId: string) =>
  useSubSessionStore.getState().records[`${tabId}/${itemId}`]?.refusal ?? null;
const personSays = (tabId: string, text: string) =>
  followSubSessionEvent(tabId, { kind: 'user', text, origin: 'composer', images: 0 });
const turnEnds = (tabId: string) =>
  followSubSessionEvent(tabId, { kind: 'turn_end', turn: 't', reason: 'answer', detail: '' });
const lastMessage = (tabId: string) => play.answers(tabId).at(-1)?.message ?? '';

/** The person asks for a sub-session and Claude asks to start one. */
async function asked(parent: string): Promise<void> {
  await say(parent, WORDS);
  await askStart(parent, ASKED);
}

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

  it('goes for the person’s message as the daemon typed it in', async () => {
    const parent = await openParent();
    await asked(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(childOf(parent)).toBeDefined();
  });

  it('never goes from a message the app passed on', async () => {
    const parent = await openParent();
    // As a sub-session's words would reach it: through the box, but not from the person.
    post(parent, { kind: 'message', text: WORDS });
    await pass(2000);
    expect(userTexts(parent)).toEqual([WORDS]);
    await askStart(parent, ASKED);
    expect(startCard(parent)?.state).toBe('pending');
    expect(childOf(parent)).toBeUndefined();
  });

  it('never goes in a sub-session, even for the person’s own words there', async () => {
    const parent = await openParent();
    await asked(parent);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await endTurn(parent);
    await connect(child.id);
    await pass(1500);
    await endTurn(child.id);
    await pass(100);

    await say(child.id, WORDS);
    await askStart(child.id, ASKED);
    expect(startCard(child.id)?.state).toBe('pending');
    expect(childOf(child.id)).toBeUndefined();
  });
});

describe('a sub-session', () => {
  it('starts in its parent’s mode, never in one its folder remembers', async () => {
    const parent = await openParent('default');
    rememberFolderPrefs(INSTANCE, CWD, { mode: 'auto' });
    await asked(parent);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    expect(child.mode).toBe('default');
    await endTurn(parent);
    await connect(child.id);
    expect(play.starts.at(-1)?.mode).toBe('default');

    play.setControls(parent, { mode: 'acceptEdits' });
    await asked(parent);
    const next = childrenOf(parent).at(-1);
    expect(next?.mode).toBe('acceptEdits');
  });

  it('works where its parent works now, as in a worktree the parent moved into', async () => {
    const parent = await openParent();
    const worktree = `${CWD}/.claude/worktrees/fix-login`;
    play.desktop(parent, { sessionCwd: worktree });
    await asked(parent);
    expect(childOf(parent)?.cwd).toBe(worktree);
  });

  it('is refused where its parent says it works but may not start one', async () => {
    const parent = await openParent();
    play.desktop(parent, { sessionCwd: '/etc' });
    await asked(parent);
    const card = startCard(parent);
    expect(card?.state).toBe('denied');
    expect(refusalOf(parent, card?.id ?? '')).toBe('folder');
    expect(lastMessage(parent)).toBe('That folder is not shared with this account.');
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
    await asked(parent);
    const card = startCard(parent);
    expect(card?.state).toBe('denied');
    expect(refusalOf(parent, card?.id ?? '')).toBe('account');
    expect(lastMessage(parent)).toContain(
      `already has ${MAX_ACCOUNT_SUB_SESSIONS} sub-sessions open`,
    );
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

describe('a sub-session the daemon can no longer run', () => {
  it('is told to its parent, and takes no message from it', async () => {
    const parent = await openParent();
    await asked(parent);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await endTurn(parent);
    await connect(child.id);
    await play.end(child.id, 'failed');
    await pass(2000);
    const [report = ''] = userTexts(parent).filter((text) => text.startsWith(REPORT_HEAD));
    expect(report).toContain(
      `(id ${child.newSession}) fell back to a plain terminal before its task could go in`,
    );
    await endTurn(parent);

    const sent = await play.askMessage(parent, child.newSession ?? '', 'Also the tests.');
    expect(sent?.decision).toBe('deny');
    expect(sent?.message).toContain('fell back to a plain terminal and takes no messages');
  });

  it('that simply ended is no fallback: its parent hears nothing of a plain terminal', async () => {
    const parent = await openParent();
    await asked(parent);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await endTurn(parent);
    await connect(child.id);
    await play.end(child.id, 'exited');
    await pass(2000);
    expect(userTexts(parent).some((text) => text.includes('fell back to a plain terminal'))).toBe(
      false,
    );
    await endTurn(parent);

    const sent = await play.askMessage(parent, child.newSession ?? '', 'Also the tests.');
    expect(sent?.decision).toBe('deny');
    expect(sent?.message).toContain('That sub-session has ended');
  });
});
