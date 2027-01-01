// A conversation started again goes on as the same conversation: the same Claude Code session, at
// the effort it ran at, and a sub-session under its parent, found by the id its parent was given.
// Played on a stand-in for the daemon through the app's own flows: a tab taken up again from the
// list, the app starting again, a rewind to a copy, `/clear`, a name its agent gives it at last, an
// ended tab started again in place.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { resumeConversation } from '@/features/terminal/conversationActions';
import type { Provider } from '@/ipc/types';
import { branch } from '../branch/branchActions';
import { forgetChat } from '../chatTabs';
import { endedSession } from '../ownSession';
import { rememberFolderPrefs, useFolderPrefs } from '../prefs/folderPrefs';
import { saidProvider } from '../provider';
import { INSTANCE } from '../viewer/fixtures/daemonLog';
import { forgetStarts } from './subSessionAdopt';
import { sessionTabOf } from './subSessionIds';
import { startAskOf } from './subSessionModel';
import { followPlaces } from './subSessionPlaces';
import {
  chat,
  childOf,
  listed,
  listIn,
  pass,
  settle,
  startCard,
  terminal,
  userTexts,
} from './subSessionTestParts';
import { CWD, playSubSessions, SLOT } from './subSessionTestPlay';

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

/** The tab's conversation ends, as when the account stopped or its `claude` crashed. */
async function end(tabId: string): Promise<void> {
  await play.end(tabId);
  terminal().updateTab(tabId, { phase: 'exited', exitCode: 1 });
  await pass(500);
}

/** The app quits: its tabs and what they held go; what it keeps across launches stays. */
async function quit(): Promise<void> {
  for (const tabId of Object.keys(terminal().tabs)) {
    forgetChat(tabId);
    releaseChatHost(tabId);
  }
  terminal().closeAll();
  forgetStarts();
  await pass(500);
}

/** The person opens a conversation from the list, as `useSidebarOpen` does. */
async function takeUp(session: string, provider?: Provider): Promise<string> {
  const options = { chat: true, resume: session, ...saidProvider(provider) };
  const tabId = terminal().openTab(SLOT, 'claude', CWD, options);
  await connect(tabId);
  return tabId;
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
  const given = startAskOf(startCard(parent)?.input)?.session;
  if (!given) throw new Error('the parent was given no id');
  return { parent, child: child.id, given };
}

/** The sub-session is under its parent, and the parent's card leads to it by the id given. */
async function reachesChild(parent: string, given: string, child: string): Promise<void> {
  await play.idle(parent);
  expect(terminal().tabs[child]?.parent).toBe(parent);
  expect(sessionTabOf(SLOT, given)).toBe(child);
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

    await quit();
    const again = await takeUp(parentSession);
    const back = await takeUp(childSession);
    // The list nests them, as the daemon has them.
    const conversations = [listed(parentSession), listed(childSession, { parent: parentSession })];
    followPlaces(listIn(SLOT, conversations));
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

describe('a sub-session whose start was answered before its agent named it', () => {
  /** One the parent's card has by a stand-in: its tab, opened by that, has yet to start. */
  async function startedLate(): Promise<{ parentSession: string; child: string; given: string }> {
    const parent = await openParent();
    await askStart(parent, { ...TASK, provider: 'codex' });
    const child = childOf(parent);
    const given = startAskOf(startCard(parent)?.input)?.session;
    if (!child || !given) throw new Error('no sub-session opened');
    return { parentSession: chat(parent).sessionId ?? '', child: child.id, given };
  }

  it('is found by the id on the card once it is named, and in the next launch', async () => {
    const { parentSession, child, given } = await startedLate();
    await connect(child);
    const named = await play.name(given);
    expect(chat(child).sessionId).toBe(named);
    for (const session of [given, named]) expect(sessionTabOf(SLOT, session)).toBe(child);

    await quit();
    const again = await takeUp(parentSession);
    const back = await takeUp(named, 'codex');
    for (const session of [given, named]) expect(sessionTabOf(SLOT, session)).toBe(back);
    expect(Object.keys(terminal().tabs)).toEqual([again, back]);
  });

  it('opens under its parent when it was named while the app was closed', async () => {
    const { parentSession, given } = await startedLate();
    await quit();
    const named = await play.name(given);
    const again = await takeUp(parentSession);
    const child = childOf(again);
    expect(child).toMatchObject({ provider: 'codex', resume: named, isBackground: true });
    expect(sessionTabOf(SLOT, given)).toBe(child?.id);
  });

  it('opens in no second tab when it has one by its own name', async () => {
    const { parentSession, given } = await startedLate();
    await quit();
    const named = await play.name(given);
    const own = await takeUp(named, 'codex');
    const again = await takeUp(parentSession);
    await pass(3000);
    expect(sessionTabOf(SLOT, given)).toBe(own);
    expect(Object.keys(terminal().tabs)).toEqual([own, again]);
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
