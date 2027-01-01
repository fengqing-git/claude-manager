// What a conversation still does here ends when it goes on in a terminal, so the person is asked
// first: by this window, which knows what that is, or once the background service refused, which
// always knows whether there is any.
import { create } from 'zustand';
import { type ChatState, isBusy } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sendButtonOf } from '@/features/claudeChat/queue/sendButton';
import { tabActivityOf } from '@/features/claudeChat/tabActivity';
import { runningCount } from '@/features/claudeChat/tasks/panelTasks';
import type { Work } from '@/features/continueInDesktop/work';
import type { ApiError } from '@/ipc/types';

/** The chat tab whose person is being asked, or none. */
export const useStopAsk = create<{ tabId: string | null }>(() => ({ tabId: null }));

function workOf(chat: ChatState | undefined): Work | null {
  if (!chat) return null;
  const tasks = runningCount(chat.tasks);
  const work = { tasks, queued: chat.waiting.length, button: sendButtonOf(chat) };
  const activity = tabActivityOf(chat);
  if (activity === 'waiting') return { kind: 'waiting', ...work };
  if (activity === 'working' || isBusy(chat)) return { kind: 'working', ...work };
  return tasks > 0 ? { kind: 'tasks', ...work } : null;
}

/** What the tab's conversation does here, as this window knows it; null when it rests. */
export function workIn(tabId: string): Work | null {
  return workOf(useChatStore.getState().chats[tabId]);
}

/** The background service found something at work that this window may not know of. */
export function isAtWork(error: ApiError | null): boolean {
  return error?.code === 'conversation_in_use' && error.params?.atWork === 'true';
}
