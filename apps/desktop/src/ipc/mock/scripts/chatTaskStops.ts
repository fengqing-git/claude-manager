// The background tasks of a chat tab's scripted session, and the CLI's `TaskStop` the plugin runs
// for the view: a stopped task says it ended at once, and what it still meant to do never comes.
import { isPlainName, isRequestId } from './wireChecks';

/** How long `TaskStop` takes to answer, and the task's own word to follow. */
const STOP_MS = 300;
const ENDED_MS = 100;
const MAX_TASK_CHARS = 256;
/** What `TaskStop` says of a monitor it cannot stop. */
export const CANNOT_STOP = 'Task cannot be stopped';

export interface MockTask {
  kind: 'shell' | 'agent' | 'monitor';
  /** The call that started it. */
  tool: string;
  title: string;
  /** What a command has written so far. */
  output?: string;
  /** Runs once the task has said it ended because it was stopped. */
  onStopped?: () => void;
}

export interface StopCommand {
  type: string;
  requestId?: unknown;
  task?: unknown;
}

export function createTaskStops(session: {
  event(value: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
}) {
  const { event, schedule } = session;
  const running = new Map<string, MockTask>();

  /** The task's own word that it ended, as the CLI sends it for a stopped task. */
  const sayStopped = (id: string, task: MockTask) => {
    if (task.kind === 'agent') {
      event({ kind: 'agent_end', agent: id, reason: 'aborted', answer: '' });
    } else {
      event({
        kind: 'task_end',
        task: id,
        tool: task.tool,
        status: 'killed',
        summary: `Background command "${task.title}" was stopped`,
        result: task.output ?? '',
      });
    }
    task.onStopped?.();
  };

  const stop = (requestId: string, id: string) => {
    const task = running.get(id);
    if (!task || task.kind === 'monitor') {
      const text = task ? CANNOT_STOP : `No running task found with ID: ${id}`;
      event({ kind: 'task_stop', requestId, task: id, ok: false, text });
      return;
    }
    running.delete(id);
    const text = `Successfully stopped task: ${id} (${task.title})`;
    event({ kind: 'task_stop', requestId, task: id, ok: true, text });
    schedule(ENDED_MS, () => sayStopped(id, task));
  };

  return {
    started(id: string, task: MockTask): void {
      running.set(id, task);
    },

    /** The task ended by itself. */
    ended(id: string): void {
      running.delete(id);
    },

    /** Plays a step of task `id` after `milliseconds`, unless it was stopped by then. */
    later(id: string, milliseconds: number, step: () => void): void {
      schedule(milliseconds, () => {
        if (running.has(id)) step();
      });
    },

    /** Answers `stop_task`; false when `command` is something else. */
    answer(command: StopCommand): boolean {
      if (command.type !== 'stop_task') return false;
      const { requestId, task } = command;
      if (!isRequestId(requestId) || !isPlainName(task, MAX_TASK_CHARS)) return true;
      schedule(STOP_MS, () => stop(requestId, task));
      return true;
    },
  };
}

export type TaskStops = ReturnType<typeof createTaskStops>;
