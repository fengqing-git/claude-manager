// A conversation started again goes on as the same conversation: the same Claude Code session, at
// the effort it ran at, and a sub-session under the id its parent was given. Played on a stand-in
// for the daemon through the app's own flows: a tab taken up again from the list, the app starting
// again, a rewind to a copy, `/clear`, an ended tab started again in place.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endedSession } from '@/features/sidebar/useSidebarOpen';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { resumeConversation } from '@/features/terminal/conversationActions';
import { branch } from '../branch/branchActions';
import { forgetChat } from '../chatTabs';
import { rememberFolderPrefs, useFolderPrefs } from '../prefs/folderPrefs';
import { INSTANCE } from '../viewer/fixtures/daemonLog';
import {
  CWD,
  chat,
  childOf,
  pass,
  playSubSessions,
  SLOT,
  settle,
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

const TASK = { title: 'Fix login', prompt: 'Fix the token refresh.', isAsked: true };

beforeEach(() => play.setUp());
afterEach(async () => {
  await play.tearDown();
  useFolderPrefs.setState({ folders: {} });
});

/** The ids the parent's `list_sessions` names. */
async function listedIds(parent: string): Promise<string[]> {
  const listed = await play.askSessions(parent);
  const sessions = (listed?.answers.sessions ?? []) as { id: string }[];
  return sessions.map((session) => session.id);
}

/** The tab's conversation ends, as when the account stopped or its `claude` crashed. */
async function end(tabId: string): Promise<void> {
  await play.end(tabId);
  terminal().updateTab(tabId, { phase: 'exited', exitCode: 1 });
  await pass(500);
}

/** A parent with one sub-session that has done its task, and the id the parent was given. */
async function startedChild(): Promise<{ parent: string; child: string; given: string }> {
  const parent = await openParent();
  await say(parent, 'Split the login fix off.');
  await askStart(parent, TASK);
  const child = childOf(parent);
  if (!child) throw new Error('no sub-session opened');
  await pass(400);
  await endTurn(parent);
  await connect(child.id);
  await pass(1500);
  expect(userTexts(child.id)[0]?.startsWith(TASK.title)).toBe(true);
  await endTurn(child.id);
  await play.idle(parent);
  const [given] = await listedIds(parent);
  if (!given) throw new Error('the parent was given no id');
  return { parent, child: child.id, given };
}

/** The parent lists its sub-sessions and messages the one it started, by the id it was given. */
async function reachesChild(parent: string, given: string, child: string): Promise<void> {
  await play.idle(parent);
  expect(await listedIds(parent)).toEqual([given]);
  const sent = await play.askMessage(parent, given, 'Also check the logout.');
  expect(sent).toMatchObject({ decision: 'allow', answers: { id: given } });
  await play.idle(child);
  expect(userTexts(child).at(-1)).toMatch(/^\[Message from the conversation that started this one/);
}

describe('a sub-session started again', () => {
  it('keeps the id its parent was given when it is taken up in a new tab', async () => {
    const { parent, child, given } = await startedChild();
    const session = chat(child).sessionId;
    await end(child);

    // 「接續對話」 from the list takes an ended tab up in a new tab where it was.
    const ended = terminal().tabs[child];
    const resumed = ended ? resumeConversation(child, endedSession(ended) ?? '') : null;
    if (!resumed) throw new Error('not taken up again');
    await connect(resumed);
    expect(play.starts.at(-1)?.resume).toEqual({ session, isFork: false });
    expect(chat(resumed).sessionId).toBe(session);
    expect(terminal().tabs[resumed]?.parent).toBe(parent);

    await reachesChild(parent, given, resumed);
  });

  it('keeps its id across a start of the app, taken up again from the list', async () => {
    const { child, given, parent } = await startedChild();
    const parentSession = chat(parent).sessionId ?? '';
    const childSession = chat(child).sessionId ?? '';

    // The app quits: its tabs and what they held go; what it keeps across launches stays.
    for (const tabId of Object.keys(terminal().tabs)) {
      forgetChat(tabId);
      releaseChatHost(tabId);
    }
    terminal().closeAll();
    await pass(500);

    // The person opens both from the list again, as `useSidebarOpen` does.
    const again = terminal().openTab(SLOT, 'claude', CWD, { chat: true, resume: parentSession });
    await connect(again);
    const back = terminal().openTab(SLOT, 'claude', CWD, { chat: true, resume: childSession });
    await connect(back);
    expect(terminal().tabs[back]?.parent).toBe(again);

    await reachesChild(again, given, back);
  });

  it('stays under its parent, by the same id, when it is rewound to a copy', async () => {
    const { parent, child, given } = await startedChild();
    const session = chat(child).sessionId;
    const copy = crypto.randomUUID();
    play.answerAsk('copy_session', [{ type: 'session_copied', id: copy, prompt: '', images: 0 }]);
    expect(await settle(branch(child, { at: null, mode: 'all' }, 'rewind', 'reply', null))).toBe(
      'done',
    );
    const rewound = childOf(parent);
    if (!rewound) throw new Error('the copy is not under the parent');
    expect(rewound.id).not.toBe(child);
    expect(rewound.resume).toBe(copy);
    expect(rewound.resume).not.toBe(session);
    await connect(rewound.id);
    await reachesChild(parent, given, rewound.id);
  });

  it('keeps the id it was started with after its tab moves to a new session', async () => {
    const { parent, child, given } = await startedChild();
    // `/clear` in its tab: the CLI goes on in a new session.
    const cleared = await play.clear(child);
    expect(chat(child).sessionId).toBe(cleared);
    await reachesChild(parent, given, child);
  });
});

describe('a conversation started again in its tab', () => {
  it('goes on at the effort it ran at, not the one the folder was last set to', async () => {
    const parent = await openParent();
    play.setControls(parent, { effort: 'max' });
    await say(parent, '你好');
    await endTurn(parent);
    // Another conversation in the folder is set to another effort meanwhile.
    rememberFolderPrefs(INSTANCE, CWD, { effort: 'low' });
    const session = chat(parent).sessionId;
    await end(parent);

    await connect(parent, { resume: session ?? '' });
    expect(play.starts.at(-1)).toMatchObject({
      resume: { session, isFork: false },
      effort: 'max',
    });
  });
});
