// When a task newly needs the person, and when a worker newly cannot work at all: each worth one
// reminder, and none for what was so before the app started.
import type { CrewTask, CrewWorker } from '@/ipc/types';
import { workerKey } from '../model/workers';

/** One need of the person's: another question of the same task is another need. */
function needOf(task: CrewTask): string {
  return `${task.id}:${task.question?.id ?? `${task.state}:${task.since}`}`;
}

export class NeedsWatch {
  private readonly told = new Set<string>();

  constructor(private readonly startedAt: number) {}

  /** What was so already: nothing of it is news. */
  know(tasks: readonly CrewTask[]): void {
    for (const task of tasks) if (task.next === 'you') this.told.add(needOf(task));
  }

  /** Whether the change of `task` is a new need, which is told once. */
  isNew(task: CrewTask): boolean {
    if (task.next !== 'you') return false;
    const need = needOf(task);
    if (this.told.has(need)) return false;
    this.told.add(need);
    // A command 駕駛員 passed on became the person's when it was passed on, not when it was asked.
    const at = task.question?.passedOn?.at ?? task.question?.at ?? task.since;
    return Date.parse(at) >= this.startedAt || !Number.isFinite(Date.parse(at));
  }
}

export class WorkersWatch {
  private before: Map<string, CrewWorker['state']> | null = null;

  /** Workers that just became unavailable; the first list says only how things are. */
  changed<Worker extends CrewWorker>(workers: readonly Worker[]): Worker[] {
    const before = this.before;
    this.before = new Map(workers.map((worker) => [workerKey(worker.worker), worker.state]));
    if (!before) return [];
    return workers.filter((worker) => {
      const was = before.get(workerKey(worker.worker));
      return worker.state === 'unavailable' && was !== undefined && was !== 'unavailable';
    });
  }
}
