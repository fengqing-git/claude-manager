import { create } from 'zustand';
import type { TeamJob, TeamJobState } from '@/ipc/types';

/** Endings the person should look at; a cancel is their own doing and needs no reminder. */
const NOTEWORTHY: readonly TeamJobState[] = ['done', 'failed'];
/** Changes worth a reminder when the task's card is out of sight: handed in is one of them. */
const ANNOUNCED: readonly TeamJobState[] = ['review', 'done', 'failed', 'paused'];

/** A task in one state: seeing it done does not count as seeing it fail after a reply. */
export function seenKey(job: Pick<TeamJob, 'id' | 'state'>): string {
  return `${job.id}:${job.state}`;
}

export function isNoteworthy(state: TeamJobState): boolean {
  return NOTEWORTHY.includes(state);
}

/** Tasks that ended since the person last looked: the Dock's number. */
export function unseenCount(jobs: readonly TeamJob[], seen: ReadonlySet<string>): number {
  return jobs.filter((job) => isNoteworthy(job.state) && !seen.has(seenKey(job))).length;
}

/** Tasks that just reached a state worth a reminder, as the list moved from `before` to now. */
export function arrivals(
  before: ReadonlyMap<string, TeamJobState>,
  jobs: readonly TeamJob[],
): TeamJob[] {
  return jobs.filter((job) => {
    const was = before.get(job.id);
    return was !== undefined && was !== job.state && ANNOUNCED.includes(job.state);
  });
}

interface SeenStore {
  seen: ReadonlySet<string>;
  /** Cards on screen now, by task. */
  visible: Readonly<Record<string, number>>;
  isBoardOpen: boolean;
}

export const useSeenStore = create<SeenStore>()(() => ({
  seen: new Set<string>(),
  visible: {},
  isBoardOpen: false,
}));

export function markSeen(jobs: readonly Pick<TeamJob, 'id' | 'state'>[]): void {
  const { seen } = useSeenStore.getState();
  const keys = jobs.map(seenKey).filter((key) => !seen.has(key));
  if (keys.length > 0) useSeenStore.setState({ seen: new Set([...seen, ...keys]) });
}

/** A card came into view or left it; several cards may show one task. */
export function setCardVisible(job: string, isVisible: boolean): void {
  useSeenStore.setState((state) => {
    const count = Math.max(0, (state.visible[job] ?? 0) + (isVisible ? 1 : -1));
    const { [job]: _old, ...rest } = state.visible;
    return { visible: count > 0 ? { ...rest, [job]: count } : rest };
  });
}

export function isInSight(job: string): boolean {
  const { visible, isBoardOpen } = useSeenStore.getState();
  return isBoardOpen || (visible[job] ?? 0) > 0;
}

export function setBoardOpen(isOpen: boolean): void {
  useSeenStore.setState({ isBoardOpen: isOpen });
}

/** A deleted task: nothing about it is remembered, and no card of it counts as on screen. */
export function forgetJob(job: string): void {
  useSeenStore.setState((state) => {
    const prefix = `${job}:`;
    const seen = [...state.seen].filter((key) => !key.startsWith(prefix));
    const { [job]: _gone, ...visible } = state.visible;
    return seen.length === state.seen.size && !(job in state.visible)
      ? state
      : { seen: new Set(seen), visible };
  });
}
