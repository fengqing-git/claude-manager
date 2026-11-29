import type { TFunction } from 'i18next';
import { showToast } from '@/ui/Toast';
import { showChatPane } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { clearRefs } from '../team/teamRefs';
import { clearFinished, revealTasks } from './taskModel';
import { openTasksInTerminal, type StopResult, stopTask } from './taskStop';
import { closeTasksPanel, updateTasksPanel, useTasksPanelStore } from './tasksPanelStore';

const STOP_REASON_CHARS = 300;
const UNANSWERED: StopResult = { status: 'unanswered' };
/** Stops asked for and not yet answered, so a row drawn again still shows its own. */
const stopping = new Map<string, Promise<StopResult>>();

function changeTasks(tabId: string, change: typeof clearFinished): void {
  useChatStore.setState((state) => {
    const chat = state.chats[tabId];
    return chat
      ? { chats: { ...state.chats, [tabId]: { ...chat, tasks: change(chat.tasks) } } }
      : state;
  });
}

export function openTasksPanel(tabId: string): void {
  showChatPane(tabId, 'chat');
  updateTasksPanel(tabId, (panel) => ({ ...panel, isOpen: true }));
}

export function toggleTasksPanel(tabId: string, isShowingChat: boolean): void {
  const isOpen = useTasksPanelStore.getState().tabs[tabId]?.isOpen === true;
  if (isOpen && isShowingChat) closeTasksPanel(tabId);
  else openTasksPanel(tabId);
}

/** From a line in the conversation: the panel, opened at that task, even one cleared from it. */
export function showTasks(tabId: string, ids: readonly string[]): void {
  changeTasks(tabId, (tasks) => revealTasks(tasks, ids));
  openTasksPanel(tabId);
  // Several side by side have no one row to point at: the panel itself is the answer.
  const only = ids.length === 1 ? ids[0] : undefined;
  updateTasksPanel(tabId, (panel) => ({
    ...panel,
    isFinishedOpen: true,
    expanded: only ? [...new Set([...panel.expanded, only])] : panel.expanded,
    focus: only ? { id: only, serial: (panel.focus?.serial ?? 0) + 1 } : null,
  }));
}

/** `finishedJobs`: the tab's tasks for other accounts that ended, as the daemon's list says. */
export function clearFinishedTasks(tabId: string, finishedJobs: readonly string[] = []): void {
  changeTasks(tabId, clearFinished);
  useChatStore.setState((state) => {
    const chat = state.chats[tabId];
    if (!chat || finishedJobs.length === 0) return state;
    const teamJobs = clearRefs(chat.teamJobs, finishedJobs);
    return { chats: { ...state.chats, [tabId]: { ...chat, teamJobs } } };
  });
  updateTasksPanel(tabId, (panel) => ({ ...panel, expanded: [], focus: null }));
}

export function toggleTaskDetails(tabId: string, id: string): void {
  updateTasksPanel(tabId, (panel) => ({
    ...panel,
    expanded: panel.expanded.includes(id)
      ? panel.expanded.filter((other) => other !== id)
      : [...panel.expanded, id],
  }));
}

const stopKey = (tabId: string, taskId: string) => `${tabId}\u0000${taskId}`;

export function pendingStop(tabId: string, taskId: string): Promise<StopResult> | undefined {
  return stopping.get(stopKey(tabId, taskId));
}

/**
 * Stops a background task from its row. When the CLI says no, or says nothing, a toast tells why
 * and offers `/tasks` in the terminal, once however often the row asked.
 */
export function stopFromPanel(tabId: string, taskId: string, t: TFunction): Promise<StopResult> {
  const key = stopKey(tabId, taskId);
  const known = stopping.get(key);
  if (known) return known;
  const request = stopTask(tabId, taskId)
    .catch(() => UNANSWERED)
    .then((result) => {
      stopping.delete(key);
      if (result.status !== 'done') {
        const reason =
          result.status === 'failed' ? result.reason.trim().slice(0, STOP_REASON_CHARS) : '';
        showToast({
          title: t('chat.tasks.stopFailed'),
          description: reason || t('chat.tasks.stopFailedLead'),
          tone: 'warn',
          action: {
            label: t('chat.tasks.stopInTerminal'),
            onAction: () => void openTasksInTerminal(tabId),
          },
        });
      }
      return result;
    });
  stopping.set(key, request);
  return request;
}
