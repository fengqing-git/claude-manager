// What of a task the rail's search matches in the app; the daemon searches its spec, report and
// changed files besides (`crew.tasks`).
import type { CrewTask } from '@/ipc/types';

export function matches(task: CrewTask, query: string): boolean {
  const wanted = query.trim().toLocaleLowerCase();
  if (wanted === '') return false;
  return [task.id, task.ref, task.title, task.summary, ...(task.scope ?? [])].some((text) =>
    text?.toLocaleLowerCase().includes(wanted),
  );
}
