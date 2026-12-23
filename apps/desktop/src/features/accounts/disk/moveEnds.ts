import type { DiskMoveOutcome, InstanceId, InstanceStatus } from '@/ipc/types';
import { showToast, type ToastMessage, toastQueue } from '@/ui/Toast';

/** What went wrong with a move, as its sheet explains it. */
export type MoveTrouble = Extract<DiskMoveOutcome, { kind: 'failed' | 'startFailed' }>;

interface End {
  outcome: DiskMoveOutcome;
  /** The account's status as last heard: a move's end and what the state says come apart. */
  status: InstanceStatus;
  toast: string | null;
}

/** How the last move of each account's sandbox ended, for as long as that is news. */
const ends = new Map<InstanceId, End>();

function closeToast(end: End | undefined): void {
  if (!end?.toast) return;
  toastQueue.close(end.toast);
  end.toast = null;
}

/** A move ended: what its toast says takes the place of the last one's. */
export function moveEnded(
  instance: InstanceId,
  outcome: DiskMoveOutcome,
  status: InstanceStatus,
): void {
  closeToast(ends.get(instance));
  ends.set(instance, { outcome, status, toast: null });
}

/** Says how the move ended, until that is read or no longer so. */
export function sayMoveEnd(
  instance: InstanceId,
  message: ToastMessage,
  options?: { timeout: number },
): void {
  const end = ends.get(instance);
  if (end) end.toast = showToast(message, options);
}

/** What of `outcome` a move's sheet explains. */
export function troubleOf(outcome: DiskMoveOutcome): MoveTrouble | undefined {
  return outcome.kind === 'failed' || outcome.kind === 'startFailed' ? outcome : undefined;
}

/** The sheet says it from here on. */
export function hushMoveEnd(instance: InstanceId): void {
  closeToast(ends.get(instance));
}

export function forgetMoveEnd(instance: InstanceId): void {
  closeToast(ends.get(instance));
  ends.delete(instance);
}

/** Whether the account moves again, or, unable to start before, has started or gone back. */
function isPast({ outcome, status: before }: End, now: InstanceStatus): boolean {
  if (now.state.kind === 'moving') return before.state.kind !== 'moving';
  if (outcome.kind !== 'startFailed') return false;
  const wentBack = before.oldDisk?.canGoBack === true && now.oldDisk?.canGoBack !== true;
  return now.state.kind === 'running' || wentBack;
}

/** What the account's status says by now. */
export function followMoveEnd(instance: InstanceId, status: InstanceStatus): void {
  const end = ends.get(instance);
  if (!end) return;
  if (isPast(end, status)) forgetMoveEnd(instance);
  else end.status = status;
}
