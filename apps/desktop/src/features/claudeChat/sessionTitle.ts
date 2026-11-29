// The title Claude Code keeps for a session, read from its file through the tab's bridge: one a
// person gave with `/rename`, or the one Claude Code made up after the first turns. Asked when the
// session is known, after each turn and after `/rename`; a failed read keeps what was known.
import { send } from './chatRoute';
import { useChatStore } from './chatStore';
import type { HistoryMessage } from './history/historyProtocol';
import { requestIdOf } from './requestIds';

const PREFIX = 'title-';
let nextRequest = 1;

/** Asks for the title of the session the tab holds; nothing happens before it holds one. */
export function askSessionTitle(tabId: string): void {
  const session = useChatStore.getState().chats[tabId]?.sessionId;
  if (!session) return;
  const requestId = requestIdOf('title', nextRequest++);
  send(tabId, { type: 'read_title', requestId, id: session });
}

/** Whether a history answer is about a title, which nothing else waits for. */
export function isTitleAnswer(message: HistoryMessage): boolean {
  return message.requestId.startsWith(PREFIX);
}

export function receiveSessionTitle(
  tabId: string,
  message: Extract<HistoryMessage, { type: 'session_title' }>,
): void {
  if (message.title === null) return;
  useChatStore.getState().setCliTitle(tabId, {
    session: message.id,
    title: message.title,
    isCustom: message.isCustom,
  });
}
