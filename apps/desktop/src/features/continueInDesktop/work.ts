// What a conversation still does here, as this window knows it: for the question before it goes
// to Claude Desktop, and for how long it is waited for. The daemon has the last word.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { accountTabHolding } from '@/features/claudeChat/history/historyActions';
import { limitKeeping } from '@/features/claudeChat/limit/limitModel';
import { tabActivityOf } from '@/features/claudeChat/tabActivity';
import { runningCount } from '@/features/claudeChat/tasks/panelTasks';
import { chatKey, useRunningTasksStore } from '@/features/sidebar/useDaemonRunningTasks';
import type { MoveSubject } from './moves';

/**
 * `waiting`: for the person's answer. `busy`: the daemon says it works, and nothing here says at
 * what, as in a terminal of the account.
 */
export type WorkKind = 'working' | 'waiting' | 'tasks' | 'busy';

export interface Work {
  kind: WorkKind;
  /** Subagents and background tasks that run. */
  tasks: number;
  /** Messages that wait for the turn to end. */
  queued: number;
  /** They wait for the person instead: a used-up limit keeps them. */
  isKept: boolean;
}

/** Null when nothing here says that it works. */
export function workHere(subject: MoveSubject): Work | null {
  const tab = accountTabHolding(subject.slot, subject.session);
  const chat = tab ? useChatStore.getState().chats[tab] : undefined;
  const known = useRunningTasksStore.getState().chats[chatKey(subject.instance, subject.session)];
  const tasks = Math.max(chat ? runningCount(chat.tasks) : 0, known?.length ?? 0);
  const work = { tasks, queued: chat?.waiting.length ?? 0, isKept: limitKeeping(chat) !== null };
  const activity = tabActivityOf(chat);
  if (activity === 'waiting' || activity === 'working') return { kind: activity, ...work };
  return tasks > 0 ? { kind: 'tasks', ...work } : null;
}
