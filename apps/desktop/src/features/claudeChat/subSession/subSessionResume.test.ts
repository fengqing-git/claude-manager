// A conversation started again goes on as the same conversation: the same Claude Code session,
// at the effort it ran at, and a sub-session under the id its parent was given. Played on the mock
// through the app's own flows: a tab taken up again from the list, the app starting again, an
// ended tab reopened in place.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { endedSession } from '@/features/sidebar/useSidebarOpen';
import { resumeConversation } from '@/features/terminal/conversationActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ids } from '@/ipc/mock/fixtures';
import { SUB_SESSION_TASK, SUB_SESSION_WORDS } from '@/ipc/mock/scripts/chatSubSessions';
import { branch } from '../branch/branchActions';
import { closeChatBridge, forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { switchEffort } from '../effortSwitch';
import { rememberFolderPrefs } from '../prefs/folderPrefs';
import { relaunch } from '../relaunch';
import {
  CWD,
  chat,
  childOf,
  type PlayedTerminal,
  pass,
  playSubSessions,
  replies,
  SLOT,
  settle,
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

beforeEach(() => play.setUp());
afterEach(() => play.tearDown());

/** The ids the parent's last `list_sessions` named, as the mock's reply writes them. */
function listedIds(parent: string): string[] {
  const listed = chat(parent).items.findLast((item) => item.kind === 'assistant');
  const text = listed?.kind === 'assistant' ? listed.text : '';
  return [...text.matchAll(/^- (\S+)：/gm)].map((match) => match[1] ?? '');
}

/** The tab's `claude` ends, as when the account stopped or it crashed. */
async function end(tabId: string): Promise<void> {
  terminals.get(tabId)?.close();
  terminal().updateTab(tabId, { phase: 'exited', exitCode: 1 });
  closeChatBridge(tabId);
  await pass(500);
}

/** A parent with one sub-session that has done its task, and the id the parent was given. */
async function startedChild(): Promise<{ parent: string; child: string; given: string }> {
  const parent = await openParent();
  await say(parent, SUB_SESSION_WORDS.asked);
  const child = childOf(parent);
  if (!child) throw new Error('no sub-session opened');
  await connect(child.id);
  await pass(4000);
  expect(userTexts(child.id)[0]?.startsWith(SUB_SESSION_TASK.title)).toBe(true);
  await say(parent, SUB_SESSION_WORDS.list);
  await pass(800);
  const [given] = listedIds(parent);
  if (!given) throw new Error('the parent was given no id');
  return { parent, child: child.id, given };
}

/** The parent lists its sub-sessions and messages the one it started, by the id it was given. */
async function reachesChild(parent: string, given: string, child: string): Promise<void> {
  await say(parent, SUB_SESSION_WORDS.list);
  await pass(800);
  expect(listedIds(parent)).toEqual([given]);
  await say(parent, `${SUB_SESSION_WORDS.message} ${given}`);
  await pass(3000);
  expect(replies(parent)).toContain('已經把補充說明傳給子對話。');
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
    expect(terminals.get(resumed)?.args).toEqual(expect.arrayContaining(['--resume', session]));
    expect(chat(resumed).sessionId).toBe(session);

    await reachesChild(parent, given, resumed);
  });

  it('keeps its id across a start of the app, taken up again from the list', async () => {
    const { parent, child, given } = await startedChild();
    const parentSession = chat(parent).sessionId ?? '';
    const childSession = chat(child).sessionId ?? '';

    // The app quits: its tabs and what they held go; what it keeps across launches stays.
    for (const tabId of Object.keys(terminal().tabs)) {
      forgetChat(tabId);
      terminals.get(tabId)?.close();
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

  it('keeps its id when it moves to full access, a launch of its own', async () => {
    const { parent, child, given } = await startedChild();
    const session = chat(child).sessionId;
    expect(relaunch(child, 'bypass', null)).toBe(true);
    const moved = childOf(parent);
    if (!moved) throw new Error('not started again under its parent');
    await connect(moved.id);
    expect(terminals.get(moved.id)?.args).toEqual(
      expect.arrayContaining(['--resume', session, '--dangerously-skip-permissions']),
    );
    await reachesChild(parent, given, moved.id);
  });

  it('stays under its parent, by the same id, when it is rewound to a copy', async () => {
    const { parent, child, given } = await startedChild();
    const session = chat(child).sessionId;
    expect(await settle(branch(child, { at: null, mode: 'all' }, 'rewind', 'reply', null))).toBe(
      'done',
    );
    const copy = childOf(parent);
    if (!copy) throw new Error('the copy is not under the parent');
    expect(copy.id).not.toBe(child);
    expect(copy.resume).toBeDefined();
    expect(copy.resume).not.toBe(session);
    await connect(copy.id);
    await reachesChild(parent, given, copy.id);
  });

  it('keeps the id it was started with after its tab moves to a new session', async () => {
    const { parent, child, given } = await startedChild();
    // `/clear` in its tab: the CLI goes on in a new session.
    const cleared = '9b1f7f0e-1c55-4a8e-9a43-2f1c0d6b7a10';
    useChatStore.getState().receive(child, {
      type: 'event',
      event: { kind: 'turn_start', turn: 'x', session: cleared },
    });
    useChatStore.getState().receive(child, {
      type: 'event',
      event: { kind: 'turn_end', turn: 'x', reason: 'answer', detail: '' },
    });
    await pass(800);
    expect(chat(child).sessionId).toBe(cleared);
    await reachesChild(parent, given, child);
  });
});

describe('a new conversation', () => {
  it('starts under an id the tab knows before the CLI writes it', async () => {
    const tabId = await play.openParent();
    const known = useTerminalStore.getState().tabs[tabId]?.newSession;
    expect(known).toMatch(/^[0-9a-f-]{36}$/);
    expect(terminals.get(tabId)?.args).toEqual(expect.arrayContaining(['--session-id', known]));
    expect(chat(tabId).sessionId).toBe(known);
  });

  it('is taken up again when its tab never heard it was written, as in the plain terminal', async () => {
    const tabId = await play.openParent();
    const known = useTerminalStore.getState().tabs[tabId]?.newSession ?? '';
    await say(tabId, SUB_SESSION_WORDS.list);
    await pass(1500);
    expect(chat(tabId).isRunning).toBe(false);
    // What the tab held is gone, as when nothing of the conversation reached the app.
    useTerminalStore.setState((state) => {
      const { resume: _held, ...tab } = state.tabs[tabId] ?? ({} as never);
      return { tabs: { ...state.tabs, [tabId]: tab } };
    });
    await end(tabId);

    await connect(tabId);
    const args = terminals.get(tabId)?.args ?? [];
    expect(args).toEqual(expect.arrayContaining(['--resume', known]));
    expect(args).not.toContain('--session-id');
    expect(useTerminalStore.getState().tabs[tabId]?.resume).toBe(known);
  });
});

describe('a conversation opened again in its tab', () => {
  it('goes on at the effort it ran at, not the one the folder was last set to', async () => {
    const parent = await openParent();
    await say(parent, '你好');
    const result = await settle(switchEffort(parent, 'max'));
    expect(result.status).toBe('done');
    // Another conversation in the folder is set to another effort meanwhile.
    rememberFolderPrefs(ids.work, CWD, { effort: 'low' });
    const session = chat(parent).sessionId;
    await end(parent);

    await connect(parent);
    const args = terminals.get(parent)?.args ?? [];
    expect(args).toEqual(expect.arrayContaining(['--resume', session]));
    expect(args).toEqual(expect.arrayContaining(['--effort', 'max']));
  });
});
