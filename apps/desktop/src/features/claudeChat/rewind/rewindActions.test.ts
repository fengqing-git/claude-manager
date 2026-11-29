import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { takeHandover } from '../branch/handover';
import { forgetChat } from '../bridgeSession';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import {
  openChatTab,
  type PlayedBridge,
  playBridge,
  SESSION_ID,
  settled,
} from '../worktree/worktreeTestBridge';
import {
  cancelRewind,
  finishRewind,
  type RewindPoint,
  rewind,
  rewindPointAfter,
  rewindPointAt,
} from './rewindActions';

const terminal = vi.hoisted(() => ({ typed: [] as string[], isTyping: true }));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  disposeTerminal: (id: string) => forgetChat(id),
  readTerminalTail: () => '',
  inputTerminal: (_id: string, data: string) => {
    if (!terminal.isTyping) throw new Error('the terminal is gone');
    terminal.typed.push(data);
  },
}));
vi.mock('../modelDialog', () => ({ dialogClosed: () => Promise.resolve() }));

const COPY = '22222222-2222-4333-8444-555555555555';
const REF = '33333333-2222-4333-8444-555555555555';

const ITEMS: ChatItem[] = [
  { kind: 'user', id: 'user-1', text: 'fix the login', images: [], ref: REF },
  { kind: 'assistant', id: 'text-1', text: 'Done.' },
  { kind: 'user', id: 'user-2', text: 'and the tests', images: [] },
  { kind: 'assistant', id: 'text-2', text: 'Done too.' },
];
const POINT: RewindPoint = { promptId: 'user-1', ref: REF, text: 'fix the login' };

let TAB = '';
let bridge: PlayedBridge;
const chat = () => useChatStore.getState().chats[TAB];
const tabs = () => useTerminalStore.getState().order[1] ?? [];

function answerCopy() {
  const command = bridge.sent('copy_session').at(-1);
  bridge.say({
    type: 'session_copied',
    requestId: command?.requestId,
    id: COPY,
    prompt: 'fix the login',
    images: 0,
  });
}

beforeEach(async () => {
  terminal.typed.length = 0;
  terminal.isTyping = true;
  TAB = openChatTab({}, '/work/rewind');
  bridge = playBridge(TAB);
  bridge.hello({ session: SESSION_ID });
  await settled();
});

afterEach(async () => {
  for (const id of Object.keys(useTerminalStore.getState().tabs)) {
    takeHandover(id);
    forgetChat(id);
  }
  useTerminalStore.getState().closeAll();
  await settled();
});

describe('rewind points', () => {
  it('are before the prompt itself, or before the next one after a reply', () => {
    expect(rewindPointAt(ITEMS, 'user-1')).toEqual(POINT);
    expect(rewindPointAt(ITEMS, 'text-1')).toBeNull();
    expect(rewindPointAfter(ITEMS, 'text-1')).toEqual({
      promptId: 'user-2',
      ref: undefined,
      text: 'and the tests',
    });
  });

  it('give the last turn none: it is the present', () => {
    expect(rewindPointAfter(ITEMS, 'text-2')).toBeNull();
    expect(rewindPointAfter(ITEMS, 'missing')).toBeNull();
  });
});

describe('rewind', () => {
  it('rewinds the conversation alone as before: a copy up to the prompt takes the tab’s place', async () => {
    const done = rewind(TAB, POINT, 'conversation', { text: 'draft', images: [] });
    await vi.waitFor(() => expect(bridge.sent('copy_session')).toHaveLength(1));
    expect(bridge.sent('copy_session')[0]).toMatchObject({ at: REF, mode: 'before' });
    answerCopy();
    expect(await done).toBe('done');
    expect(tabs()).not.toContain(TAB);
    const opened = tabs()[0] ?? '';
    expect(useTerminalStore.getState().tabs[opened]).toMatchObject({ resume: COPY });
    expect(takeHandover(opened)?.text).toBe('fix the login\n\ndraft');
    expect(terminal.typed).toEqual([]);
  });

  it('hands the files to the terminal’s /rewind and shows it, touching nothing else', async () => {
    expect(await rewind(TAB, POINT, 'files', null)).toBe('handed_over');
    expect(terminal.typed).toEqual(['\u001b[200~/rewind\u001b[201~', '\r']);
    expect(chat()?.pane).toBe('terminal');
    expect(bridge.sent('view').at(-1)).toMatchObject({ view: 'terminal' });
    expect(chat()?.pendingRewind).toBeNull();
    expect(bridge.sent('copy_session')).toEqual([]);
  });

  it('hands the files over first for both, then offers the conversation once back', async () => {
    expect(await rewind(TAB, POINT, 'both', null)).toBe('handed_over');
    expect(chat()?.pendingRewind).toEqual(POINT);
    const done = finishRewind(TAB, null);
    expect(chat()?.pendingRewind ?? null).toBeNull();
    await vi.waitFor(() => expect(bridge.sent('copy_session')).toHaveLength(1));
    answerCopy();
    expect(await done).toBe('done');
  });

  it('lets the person decline the conversation half', async () => {
    await rewind(TAB, POINT, 'both', null);
    cancelRewind(TAB);
    expect(chat()?.pendingRewind).toBeNull();
    expect(await finishRewind(TAB, null)).toBe('failed');
  });

  it('clears the offer when a new turn starts', async () => {
    await rewind(TAB, POINT, 'both', null);
    bridge.event({ kind: 'turn_start', turn: 't9' });
    expect(chat()?.pendingRewind).toBeNull();
  });

  it('needs the prompt’s place in the file for the conversation, never for the files', async () => {
    const unsaved = { ...POINT, ref: undefined };
    expect(await rewind(TAB, unsaved, 'conversation', null)).toBe('failed');
    expect(await rewind(TAB, unsaved, 'both', null)).toBe('failed');
    expect(terminal.typed).toEqual([]);
    expect(await rewind(TAB, unsaved, 'files', null)).toBe('handed_over');
  });

  it('waits while Claude is busy', async () => {
    bridge.event({ kind: 'turn_start', turn: 't1' });
    for (const kind of ['both', 'conversation', 'files'] as const) {
      expect(await rewind(TAB, POINT, kind, null)).toBe('busy');
    }
    expect(terminal.typed).toEqual([]);
  });

  it('stays in the chat view when the menu could not be opened', async () => {
    terminal.isTyping = false;
    expect(await rewind(TAB, POINT, 'both', null)).toBe('failed');
    expect(chat()?.pane).toBe('chat');
    expect(chat()?.pendingRewind).toBeNull();
  });
});
