import { type BackgroundTask, isFinished } from './taskModel';

/** The panel's sections: at work, and what became of the rest. */
export interface PanelTasks {
  running: BackgroundTask[];
  finished: BackgroundTask[];
}

/**
 * Those at work in the order they started; the ended ones latest first. Saved ones, whose times
 * were not kept, keep the session's order.
 */
export function panelTasks(tasks: readonly BackgroundTask[]): PanelTasks {
  const shown = tasks.filter((task) => !task.isCleared);
  const endOf = (task: BackgroundTask) => task.endedAt ?? task.startedAt ?? 0;
  const ended = shown
    .map((task, order) => ({ task, order }))
    .filter(({ task }) => isFinished(task))
    .sort((a, b) => endOf(b.task) - endOf(a.task) || b.order - a.order);
  return {
    running: shown
      .filter((task) => !isFinished(task))
      .sort((a, b) => (a.startedAt ?? 0) - (b.startedAt ?? 0)),
    finished: ended.map(({ task }) => task),
  };
}

/** How many are at work now. */
export function runningCount(tasks: readonly BackgroundTask[]): number {
  return tasks.filter((task) => task.state === 'running').length;
}
