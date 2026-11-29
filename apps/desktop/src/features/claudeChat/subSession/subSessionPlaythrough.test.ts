// Plays sub-sessions on the mock through the app's own flows: Claude asks for one (the scripted
// plugin call), the card is answered, the new tab starts the way the out-of-sight terminal starts
// it, its task goes in, its turn ends, and the report reaches the parent once it can take it.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SUB_SESSION_TASK, SUB_SESSION_WORDS } from '@/ipc/mock/scripts/chatSubSessions';
import { closeChatBridge, forgetChat } from '../bridgeSession';
import { setDraftText } from '../draft/draftStore';
import { tabActivityOf } from '../tabActivity';
import { skipAsked, startAsked } from './subSessionActions';
import { REPORT_HEAD } from './subSessionModel';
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
import { parseTaskBrief } from './taskBrief';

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

beforeEach(() => play.setUp());
afterEach(() => play.tearDown());

describe('a sub-session Claude asks for', () => {
  it('waits on a card, opens under its parent on Start, and reports back', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.card);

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
    expect(useSubSessionStore.getState().titles[child.id]).toBe(SUB_SESSION_TASK.title);
    expect(startCard(parent)?.state).toBe('allowed');
    await pass(400);
    // Claude hears it started, with the id to reach it by, and its turn ends.
    expect(chat(parent).isRunning).toBe(false);

    // Its terminal starts it out of sight; the task goes in once its box can take it.
    await connect(child.id);
    await pass(1500);
    const task = userTexts(child.id)[0] ?? '';
    expect(task.startsWith(SUB_SESSION_TASK.title)).toBe(true);
    expect(task).toContain(`started from the conversation "${SUB_SESSION_WORDS.card}"`);

    // Its turn ends: the parent, idle with an empty box, gets the report as a message.
    await pass(3000);
    const report = userTexts(parent).find((text) => text.startsWith(REPORT_HEAD)) ?? '';
    expect(report).toContain(
      `"${SUB_SESSION_TASK.title}" (id ${child.newSession}) finished a turn.`,
    );
    expect(report).toContain('> `cargo test` 42 項全部通過。');
    // A mention in a report attaches nothing in the parent.
    expect(report).not.toContain('@');
  });

  it('starts at once, with no card, when the person asked for it', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    expect(child?.parent).toBe(parent);
    expect(startCard(parent)?.state).toBe('allowed');
    expect(tabActivityOf(chat(parent))).not.toBe('waiting');
  });

  it('hands in its brief with the background and the group’s notes folder, named to both', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await pass(400);
    const notes = `/home/claude1/.local/share/claude-manager/session-notes/${chat(parent).sessionId}`;
    // Claude hears where the sub-session's notes are kept.
    expect(replies(parent)).toContain(notes);

    await connect(child.id);
    await pass(1500);
    const brief = parseTaskBrief(userTexts(child.id)[0] ?? '');
    expect(brief).toEqual({
      title: SUB_SESSION_TASK.title,
      task: SUB_SESSION_TASK.prompt,
      context: SUB_SESSION_TASK.context,
      parent: SUB_SESSION_WORDS.asked,
      notes,
    });

    // The parent finds the folder again when it lists its sub-sessions.
    await pass(3000);
    await say(parent, SUB_SESSION_WORDS.list);
    await pass(800);
    expect(replies(parent).split(notes).length).toBeGreaterThan(2);
  });

  it('opens nothing when the person skips it, and Claude is told so', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.card);
    skipAsked(parent, startCard(parent)?.id ?? '');
    await pass(800);
    expect(childOf(parent)).toBeUndefined();
    expect(startCard(parent)?.state).toBe('denied');
    const replies = chat(parent).items.flatMap((item) =>
      item.kind === 'assistant' ? [item.text] : [],
    );
    expect(replies.join('')).toContain('不開子對話');
  });

  it('never sends a report over what the person is writing in the parent', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await pass(400);
    setDraftText(parent, '我還在寫這段話');
    await connect(child.id);
    await pass(5000);
    expect(userTexts(parent).some((text) => text.startsWith(REPORT_HEAD))).toBe(false);
    setDraftText(parent, '');
    await pass(1500);
    expect(userTexts(parent).some((text) => text.startsWith(REPORT_HEAD))).toBe(true);
  });

  it('lists its sub-sessions and carries a message to one', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await connect(child.id);
    await pass(4000);

    await say(parent, SUB_SESSION_WORDS.list);
    await pass(800);
    const listed = chat(parent).items.findLast((item) => item.kind === 'assistant');
    expect(listed?.kind === 'assistant' && listed.text).toContain(child.newSession ?? 'none');

    await say(parent, SUB_SESSION_WORDS.message);
    await pass(3000);
    const message = userTexts(child.id).at(-1) ?? '';
    expect(message).toMatch(/^\[Message from the conversation that started this one/);
  });

  it('tells the parent when it ended before its task went in', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await pass(400);
    // Its `claude` could not start, as when the worktree could not be made.
    terminal().updateTab(child.id, { phase: 'exited', exitCode: 1 });
    await pass(1500);
    const report = userTexts(parent).find((text) => text.startsWith(REPORT_HEAD)) ?? '';
    expect(report).toContain(`(id ${child.newSession}) closed before its task could go in`);
  });

  it('comes back with its own conversation when its `claude` ended and it is opened again', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    await connect(child.id);
    await pass(4000);
    const session = chat(child.id).sessionId;
    const task = userTexts(child.id)[0] ?? '';
    expect(task.startsWith(SUB_SESSION_TASK.title)).toBe(true);
    // The tab holds the session its task went into, though Claude started it fresh.
    expect(terminal().tabs[child.id]?.resume).toBe(session);

    // Its `claude` ends (Linux lost it, it was stopped, it crashed); the tab is opened again.
    terminals.get(child.id)?.close();
    terminal().updateTab(child.id, { phase: 'exited', exitCode: 1 });
    closeChatBridge(child.id);
    await pass(500);
    await connect(child.id);
    await pass(1500);

    expect(chat(child.id).sessionId).toBe(session);
    expect(userTexts(child.id)[0]).toBe(task);
    expect(replies(child.id)).not.toBe('');
  });

  it('stays open, a level up, when its parent closes', async () => {
    const parent = await openParent();
    await say(parent, SUB_SESSION_WORDS.asked);
    const child = childOf(parent);
    if (!child) throw new Error('no sub-session opened');
    terminal().closeTab(parent);
    expect(terminal().tabs[child.id]).toBeDefined();
    expect(terminal().tabs[child.id]?.parent).toBeUndefined();
  });
});
