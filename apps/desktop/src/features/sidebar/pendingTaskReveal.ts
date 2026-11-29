// A running task's row for a conversation no tab holds: the row takes the conversation up as its
// own row would, and once a tab holds it, that tab's tasks panel shows the task.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { accountTabHolding } from '@/features/claudeChat/history/historyActions';
import { openTasksPanel, showTasks } from '@/features/claudeChat/tasks/tasksActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';

/** Past this the person has gone elsewhere: taking it up later shows no task by itself. */
const WAIT_MS = 120_000;

interface Pending {
  slot: number;
  /** The task's id in the panel; null for the panel alone. */
  task: string | null;
  until: number;
}

const pending = new Map<string, Pending>();
let stop: (() => void) | null = null;

/** The tab's tasks panel, opened at `task` when there is one. */
export function revealTask(tab: string, task: string | null): void {
  if (task) showTasks(tab, [task]);
  else openTasksPanel(tab);
}

function check(): void {
  const now = Date.now();
  for (const [session, wanted] of pending) {
    const tab = accountTabHolding(wanted.slot, session);
    if (tab) {
      pending.delete(session);
      revealTask(tab, wanted.task);
    } else if (now > wanted.until) {
      pending.delete(session);
    }
  }
  if (pending.size === 0 && stop) {
    stop();
    stop = null;
  }
}

/** Shows `task` in the tasks panel of the tab that comes to hold `session`. */
export function revealWhenHeld(slot: number, session: string, task: string | null): void {
  pending.set(session, { slot, task, until: Date.now() + WAIT_MS });
  if (!stop) {
    const tabs = useTerminalStore.subscribe(check);
    const chats = useChatStore.subscribe(check);
    stop = () => {
      tabs();
      chats();
    };
  }
  check();
}
