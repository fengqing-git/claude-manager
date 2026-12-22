import type { DiskMoveStage, InstanceState } from '@/ipc/types';

/** Stages in which nothing has changed yet. */
const BEFORE_SWITCH: ReadonlySet<DiskMoveStage> = new Set([
  'waiting',
  'preparing',
  'copying',
  'verifying',
]);

/** Whether a move at `stage` can still be called off, the account staying where it was. */
export function canCallOff(stage: DiskMoveStage): boolean {
  return BEFORE_SWITCH.has(stage);
}

/** Whether the account's sandbox is on its way and would stay where it was if that ended now. */
export function isOpenMove(state: InstanceState): boolean {
  return state.kind === 'moving' && canCallOff(state.stage);
}
