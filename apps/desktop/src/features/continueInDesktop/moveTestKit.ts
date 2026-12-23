// Test helpers: a shell whose Claude Desktop the test moves itself, and a daemon that answers
// `conversations.continueInDesktop` as told. Only tests import this.
import { vi } from 'vitest';
import { DesktopStatuses } from '@/features/accounts/desktop/desktopStatuses';
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import type { DesktopAppBridge, DesktopStatus } from '@/ipc/desktopApp';
import { apiError, DaemonError } from '@/ipc/errors';
import type { ApiError, ContinueInDesktop, DesktopAnswer } from '@/ipc/types';
import { dismissMove, type MoveChoice, type MoveTools } from './moveFlow';
import { type MoveStep, type MoveSubject, moveKey, moveOf } from './moves';
import type { Work } from './work';

export const SESSION = '0192f7a0-0006-7000-8001-000000000005';
const FOLDER = '/Users/me/Developer/app';

export const subject: MoveSubject = {
  instance: 'work',
  slot: 1,
  session: SESSION,
  title: '首頁載入速度',
};
export const SUBJECT_KEY = moveKey(subject.instance, subject.session);

/** `Work` with nothing beside what it is at. */
export const NOTHING_MORE = { tasks: 0, queued: 0, isKept: false };

/** What the daemon refuses with before anything ends. */
export const refusal = {
  accountStopped: apiError('instance_not_running', 'The sandbox is not running', {
    account: 'claude1',
  }),
  desktopClosed: apiError('not_found', 'Claude Desktop is not open', { app: 'claude' }),
  atWork: apiError('conversation_in_use', 'the conversation is open', { place: 'linux' }),
};

export function fakeShell(first?: DesktopStatus['phase']) {
  const listeners = new Set<(status: DesktopStatus) => void>();
  const bridge = {
    isSupported: true,
    open: vi.fn(async (_instance: string) => {}),
    statuses: async () => [],
    onStatus: (listener: (status: DesktopStatus) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  } satisfies DesktopAppBridge;
  const statuses = new DesktopStatuses(bridge);
  statuses.subscribe(() => {});
  const send = (phase: DesktopStatus['phase'], error?: ApiError) => {
    const status = { instance: subject.instance, phase, ...(error ? { error } : {}) };
    for (const listener of [...listeners]) listener(status);
  };
  if (first) send(first);
  return { bridge, statuses, send };
}

type Reply = DesktopAnswer | ApiError;

/** The daemon says each of `replies` in turn, and the last one from then on. */
export function toolsFor(
  shell: ReturnType<typeof fakeShell>,
  replies: readonly (Reply | Promise<Reply>)[],
  choose: () => MoveChoice | null = () => null,
) {
  const asked: ContinueInDesktop[] = [];
  const call = vi.fn(async (_method: string, params: ContinueInDesktop) => {
    asked.push(params);
    const reply = await replies[Math.min(asked.length, replies.length) - 1];
    if (typeof reply === 'object') throw new DaemonError(reply);
    return { answer: reply };
  });
  const tools = {
    client: { call: call as unknown as DaemonClient['call'] },
    bridge: shell.bridge,
    statuses: shell.statuses,
    ask: vi.fn(async (_work: Work) => choose()),
    went: vi.fn(async (_subject: MoveSubject) => {}),
    report: vi.fn(),
  } satisfies MoveTools;
  return { tools, call, asked };
}

/** A reply the test gives when it wants to. */
export function laterReply() {
  let give: (reply: Reply) => void = () => {};
  const reply = new Promise<Reply>((resolve) => {
    give = resolve;
  });
  return { reply, give: (value: Reply) => give(value) };
}

/** A tab of the account that has the conversation open. */
export function holdingTab(chat: Partial<ChatState> = {}): string {
  const store = useTerminalStore.getState();
  const id = store.openTab(subject.slot, 'claude', FOLDER, { chat: true, resume: SESSION });
  store.updateTab(id, { phase: 'ready' });
  showChat(id, { sessionId: SESSION, ...chat });
  return id;
}

/** Where the conversation is on its way, as the strip reads it. */
export function shownStep(): MoveStep | undefined {
  return moveOf(subject.instance, subject.session)?.step;
}

export function resetMoves(): void {
  dismissMove(SUBJECT_KEY);
  useTerminalStore.getState().closeAll();
  useChatStore.setState({ chats: {} });
}
