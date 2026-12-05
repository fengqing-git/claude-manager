import type { CrewWorktreeEntry } from '@/ipc/types';
import { baseName } from '@/lib/paths';

/** Its task is under way: the daemon never takes it away. */
export function isInUse({ state }: CrewWorktreeEntry): boolean {
  return state === 'active' || state === 'hand_in';
}

/** Removing it loses work that is not on the goal's branch, so the person is told first. */
export function holdsUnmerged({ state, isMerged }: CrewWorktreeEntry): boolean {
  return !isMerged && state !== 'spare';
}

/** Worth saying on its row: work that has finished, or has no task, and is not merged. */
export function isWorthSaying(entry: CrewWorktreeEntry): boolean {
  return holdsUnmerged(entry) && !isInUse(entry);
}

export function worktreeName(entry: CrewWorktreeEntry): string {
  return entry.title ?? baseName(entry.path);
}

export function totalBytes(entries: readonly CrewWorktreeEntry[]): number {
  return entries.reduce((sum, entry) => sum + (entry.bytes ?? 0), 0);
}
