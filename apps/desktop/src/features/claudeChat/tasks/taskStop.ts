// Stopping one background task from the tasks panel: the daemon has the plugin run the CLI's own
// `TaskStop` for it. Where that is refused, the CLI's `/tasks` in the terminal can still stop it.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { showChatPane } from '../chatActions';
import { useChatStore } from '../chatStore';
import { sendMessage } from '../composerSend';
import { isChatOver } from '../stopped/endedChat';
import * as daemon from '../viewer/daemonChat';
import type { BackgroundTask } from './taskModel';

export type StopResult =
  | { status: 'done' }
  /** `reason`: the CLI's words, cut to 300 characters; empty when it gave none. */
  | { status: 'failed'; reason: string }
  | { status: 'unanswered' };

/** One stop per task at a time: a second press while one runs waits for the same answer. */
const stopping = new Map<string, Promise<StopResult>>();

/** Running, in the background, and known to the CLI by its id. */
export function canStopTask(task: BackgroundTask): boolean {
  return task.state === 'running' && task.isBackground && task.cliId !== null;
}

/**
 * The conversation is over here, or goes on in another window: whatever is sent would reach
 * whoever has it now. One that is no tab of this window's is never over.
 */
export function isOverHere(tabId: string): boolean {
  const tab = useTerminalStore.getState().tabs[tabId];
  return tab !== undefined && isChatOver(tab, useChatStore.getState().chats[tabId]);
}

/** Asks the CLI to stop the task the panel shows as `taskId`. */
export function stopTask(tabId: string, taskId: string): Promise<StopResult> {
  const key = `${tabId}\n${taskId}`;
  const running = stopping.get(key);
  if (running) return running;
  const task = useChatStore.getState().chats[tabId]?.tasks.find((each) => each.id === taskId);
  if (!task || !canStopTask(task) || isOverHere(tabId)) {
    return Promise.resolve({ status: 'failed', reason: '' });
  }
  const asked = daemon.stopTask(tabId, task.id).finally(() => stopping.delete(key));
  stopping.set(key, asked);
  return asked;
}

/** The CLI's `/tasks`, which stops tasks too, typed into the terminal, which is then shown. */
export async function openTasksInTerminal(tabId: string): Promise<void> {
  if (isOverHere(tabId)) return;
  showChatPane(tabId, 'terminal');
  await sendMessage(tabId, '/tasks', []);
}
