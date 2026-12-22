import { StageClock } from '@/lib/stageClock';
import type { DiskMoveProgress, InstanceId } from './types';

/** How moving an account's sandbox goes, with the pace this window measured. */
export interface DiskMoveReading extends DiskMoveProgress {
  /** Seconds left in this stage, once its pace has settled. */
  remaining: number | null;
  clock: StageClock;
}

export type DiskMoveMap = Record<InstanceId, DiskMoveReading>;

/** Folds one report into what is known of the moves; `now` is a steady clock's milliseconds. */
export function readDiskMove(
  map: DiskMoveMap | undefined,
  progress: DiskMoveProgress,
  now: number,
): DiskMoveMap {
  const { instance, stage, done, total } = progress;
  const clock = map?.[instance]?.clock ?? new StageClock();
  const remaining = clock.update(stage, done, total, now);
  return { ...map, [instance]: { ...progress, remaining, clock } };
}

export function forgetDiskMove(
  map: DiskMoveMap | undefined,
  instance: InstanceId,
): DiskMoveMap | undefined {
  if (!map?.[instance]) return map;
  const { [instance]: _ended, ...rest } = map;
  return rest;
}
