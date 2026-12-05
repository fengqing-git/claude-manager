// What the rail does to several tasks at once, and which of them each action can take: the same
// rules as one task's own buttons.
import type { CrewTask } from '@/ipc/types';
import { offersOf } from '../task/taskModel';
import { isHandInPending } from './handIn';

export type BatchAction = 'send' | 'merge' | 'goOn' | 'first' | 'move' | 'close';

export const BATCH_ACTIONS: readonly BatchAction[] = [
  'send',
  'merge',
  'goOn',
  'first',
  'move',
  'close',
];

/** A task whose hand-in is on its way stays as it is until that is withdrawn. */
const free = (task: CrewTask) => task.state !== 'closed' && !isHandInPending(task);

const TAKES: Readonly<Record<BatchAction, (task: CrewTask) => boolean>> = {
  send: free,
  merge: (task) => free(task) && offersOf(task).canMerge,
  goOn: (task) => offersOf(task).canGoOn,
  first: (task) => task.state === 'waiting' && task.wait !== undefined,
  move: (task) => free(task) && offersOf(task).canMove,
  close: (task) => free(task) && offersOf(task).canClose,
};

export function takers(action: BatchAction, tasks: readonly CrewTask[]): CrewTask[] {
  return tasks.filter(TAKES[action]);
}
