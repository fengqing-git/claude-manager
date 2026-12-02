// Plays sub-sessions on a stand-in for the daemon through the app's own flows: Claude asks for one
// (an `appRequest`), the card is answered, the new tab starts its conversation, its task goes in,
// its turn ends, and the report reaches the parent once it can take it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { forgetChat } from '../chatTabs';
import { setDraftText } from '../draft/draftStore';
import { tabActivityOf } from '../tabActivity';
import { skipAsked, startAsked } from './subSessionActions';
import { REPORT_HEAD } from './subSessionModel';
import { useSubSessionStore } from './subSessionStore';
import {
  CWD,
  chat,
  childOf,
  NOTES_ROOT,
  pass,
  playSubSessions,
  SLOT,
  startCard,
  terminal,
  userTexts,
} from './subSessionTestPlay';
import { parseTaskBrief } from './taskBrief';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (tabId: string) => forgetChat(tabId),
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  terminalSizeOf: () => null,
}));

const play = playSubSessions();
const { connect, openParent, say, askStart, endTurn } = play;

const PARENT_WORDS = 'Split the login fix off into a sub-session.';
const TASK = {
  title: 'Fix login',
  prompt: 'Fix the token refresh in src/auth.rs, then run the tests.',
  context: 'Tokens expire after an hour and the refresh never runs.',
  worktree: false,
  folder: null,
};
const ASKED = { ...TASK, isAsked: true };

beforeEach(() => play.setUp());
afterEach(() => play.tearDown());

const reports = (tabId: string) => userTexts(tabId).filter((text) => text.startsWith(REPORT_HEAD));

/** The person asks for a sub-session and Claude starts one: it opens at once. */
async function askedChild(parent: string) {
  await say(parent, PARENT_WORDS);
  await askStart(parent, ASKED);
  const child = childOf(parent);
  if (!child) throw new Error('no sub-session opened');
  return child;
}

describe('a sub-session Claude asks for', () => {
  it('waits on a card, opens under its parent on Start, and reports back', async () => {
    const parent = await openParent();
    await say(parent, PARENT_WORDS);
    const request = await askStart(parent, TASK);

    // The parent's turn waits on the card: amber in the list, and nothing opened yet.
    const card = startCard(parent);
    expect(card?.state).toBe('pending');
    expect(tabActivityOf(chat(parent))).toBe('waiting');
    expect(childOf(parent)).toBeUndefined();

    startAsked(parent, card?.id ?? '');
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    expect(child).toMatchObject({ parent, isBackground: true, cwd: CWD, chat: true });
    expect(terminal().active[SLOT]).toBe(parent);
    expect(useSubSessionStore.getState().titles[child.id]).toBe(TASK.title);
    expect(startCard(parent)?.state).toBe('allowed');
    await pass(400);
    // Claude hears it started, with the id to reach it by.
    expect(play.answers(parent)).toContainEqual(
      expect.objectContaining({
        request,
        decision: 'allow',
        answers: expect.objectContaining({ outcome: 'started', id: child.newSession }),
      }),
    );
    await endTurn(parent, 'Started it.');

    // It starts out of sight, under its parent; the task goes in once its box can take it.
    await connect(child.id);
    expect(play.starts.at(-1)?.parent).toBe(chat(parent).sessionId);
    await pass(1500);
    const task = userTexts(child.id)[0] ?? '';
    expect(task.startsWith(TASK.title)).toBe(true);
    expect(task).toContain(`started from the conversation "${PARENT_WORDS}"`);

    // Its turn ends: the parent, idle with an empty box, gets the report as a message.
    await endTurn(child.id, '`cargo test` 42 項全部通過。');
    await pass(3000);
    const [report = ''] = reports(parent);
    expect(report).toContain(`"${TASK.title}" (id ${child.newSession}) finished a turn.`);
    expect(report).toContain('> `cargo test` 42 項全部通過。');
  });

  it('starts at once, with no card, when the person asked for it', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    expect(child.parent).toBe(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(tabActivityOf(chat(parent))).not.toBe('waiting');
  });

  it('hands in its brief with the background and the group’s notes folder, named to both', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    await pass(400);
    const notes = `${NOTES_ROOT}/${chat(parent).sessionId}`;
    // Claude hears where the sub-session's notes are kept.
    expect(play.answers(parent).at(-1)?.answers).toMatchObject({ outcome: 'started', notes });
    await endTurn(parent);

    await connect(child.id);
    await pass(1500);
    expect(parseTaskBrief(userTexts(child.id)[0] ?? '')).toEqual({
      title: TASK.title,
      task: TASK.prompt,
      context: TASK.context,
      parent: PARENT_WORDS,
      notes,
    });

    // The parent finds the folder again when it lists its sub-sessions.
    await say(parent, 'Which sub-sessions are there?');
    expect((await play.askSessions(parent))?.answers).toMatchObject({ notes });
  });

  it('opens nothing when the person skips it, and Claude is told so', async () => {
    const parent = await openParent();
    await say(parent, PARENT_WORDS);
    const request = await askStart(parent, TASK);
    skipAsked(parent, startCard(parent)?.id ?? '');
    await pass(800);
    expect(childOf(parent)).toBeUndefined();
    expect(startCard(parent)?.state).toBe('denied');
    expect(play.answers(parent)).toEqual([
      { request, decision: 'deny', answers: { outcome: 'skipped' } },
    ]);
  });

  it('never sends a report over what the person is writing in the parent', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    await pass(400);
    await endTurn(parent);
    setDraftText(parent, '我還在寫這段話');
    await connect(child.id);
    await pass(1500);
    await endTurn(child.id);
    await pass(5000);
    expect(reports(parent)).toEqual([]);
    setDraftText(parent, '');
    await pass(1500);
    expect(reports(parent)).toHaveLength(1);
  });

  it('lists its sub-sessions and carries a message to one', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    await pass(400);
    await endTurn(parent);
    await connect(child.id);
    await pass(1500);
    await endTurn(child.id);
    await pass(3000);
    // The report went in as the parent's next turn.
    await endTurn(parent);

    await say(parent, 'How are they doing?');
    const listed = await play.askSessions(parent);
    expect(listed?.answers.sessions).toEqual([
      {
        id: child.newSession,
        title: TASK.title,
        status: 'finished, not seen yet',
        folder: CWD,
      },
    ]);

    const sent = await play.askMessage(parent, child.newSession ?? '', 'Also check the logout.');
    expect(sent).toMatchObject({ decision: 'allow', answers: { outcome: 'delivered' } });
    await endTurn(parent);
    await pass(1500);
    expect(userTexts(child.id).at(-1)).toMatch(
      /^\[Message from the conversation that started this one/,
    );
  });

  it('tells the parent when it ended before its task went in', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    await pass(400);
    await endTurn(parent);
    // Its `claude` could not start, as when the worktree could not be made.
    terminal().updateTab(child.id, { phase: 'exited', exitCode: 1 });
    await pass(1500);
    const [report = ''] = reports(parent);
    expect(report).toContain(`(id ${child.newSession}) closed before its task could go in`);
  });

  it('holds the session its task went into, to be taken up again by that id', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    await pass(400);
    await endTurn(parent);
    await connect(child.id);
    await pass(1500);
    const session = chat(child.id).sessionId;
    expect(userTexts(child.id)[0]?.startsWith(TASK.title)).toBe(true);
    expect(terminal().tabs[child.id]?.resume).toBe(session);
    // Taken up again, it goes on in that session, under the id its parent was given.
    expect(useSubSessionStore.getState().links[session ?? '']).toMatchObject({
      parent: chat(parent).sessionId,
      id: child.newSession,
    });
  });

  it('stays open, a level up, when its parent closes', async () => {
    const parent = await openParent();
    const child = await askedChild(parent);
    terminal().closeTab(parent);
    expect(terminal().tabs[child.id]).toBeDefined();
    expect(terminal().tabs[child.id]?.parent).toBeUndefined();
  });
});
