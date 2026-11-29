import type { TaskLimitChange } from '@/ipc/types';
import { TASK_LIMIT } from '@/lib/validation';

export type TaskLimitChoice = 'auto' | number;

/** The numbers offered, roughly doubling; the daemon takes any whole number up to the last. */
export const TASK_LIMIT_LADDER: readonly number[] = [
  1,
  2,
  4,
  6,
  8,
  12,
  16,
  24,
  32,
  48,
  64,
  96,
  128,
  192,
  256,
  384,
  512,
  768,
  TASK_LIMIT.max,
];

/** The numbers to offer: the ladder, with a number set elsewhere (the `cm` CLI) in its place. */
export function taskLimitNumbers(current: TaskLimitChoice): number[] {
  if (current === 'auto' || TASK_LIMIT_LADDER.includes(current)) return [...TASK_LIMIT_LADDER];
  return [...TASK_LIMIT_LADDER, current].sort((a, b) => a - b);
}

/** What the setting shows: a change on its way first, else what the daemon keeps. */
export function taskLimitChoice(
  change: TaskLimitChange | null | undefined,
  saved: number | undefined,
): TaskLimitChoice {
  if (change) return change.kind === 'set' ? change.value : 'auto';
  return saved ?? 'auto';
}

export function taskLimitChange(choice: TaskLimitChoice): TaskLimitChange {
  return choice === 'auto' ? { kind: 'auto' } : { kind: 'set', value: choice };
}
