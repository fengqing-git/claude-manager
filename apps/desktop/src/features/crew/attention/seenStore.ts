// Which results the person has looked at: a task that settled since they last opened it carries a
// dot in the rail. Kept in this window's storage; what was there before the first run is not news.
import { create } from 'zustand';
import type { CrewTask } from '@/ipc/types';

const KEY = 'cm:crew-seen';
const MAX_KEPT = 600;

interface Seen {
  /** Settled before this: seen. */
  from: number;
  /** By task, the `since` it was last seen at. */
  tasks: Readonly<Record<string, string>>;
}

function read(): Seen {
  try {
    const stored = JSON.parse(localStorage.getItem(KEY) ?? '') as Partial<Seen>;
    if (typeof stored.from === 'number' && typeof stored.tasks === 'object' && stored.tasks) {
      return {
        from: stored.from,
        tasks: Object.fromEntries(
          Object.entries(stored.tasks).filter(
            (entry): entry is [string, string] => typeof entry[1] === 'string',
          ),
        ),
      };
    }
  } catch {
    // Nothing kept yet.
  }
  const fresh: Seen = { from: Date.now(), tasks: {} };
  write(fresh);
  return fresh;
}

function write(seen: Seen): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(seen));
  } catch {
    // Only the dots are lost.
  }
}

export const useSeenStore = create<{ seen: Seen }>()(() => ({ seen: read() }));

/** A state worth a look: it settled or asks. */
function isNoteworthy(task: CrewTask): boolean {
  return task.state === 'done' || task.state === 'stopped' || task.state === 'asking';
}

export function isUnseen(task: CrewTask, seen: Seen): boolean {
  if (!isNoteworthy(task)) return false;
  // What the person did to it themselves is not news to them.
  if (task.stop?.reason === 'by_you') return false;
  const known = seen.tasks[task.id];
  if (known !== undefined) return Date.parse(task.since) > Date.parse(known);
  return Date.parse(task.since) > seen.from;
}

export function markSeen(task: Pick<CrewTask, 'id' | 'since'>): void {
  const { seen } = useSeenStore.getState();
  if (seen.tasks[task.id] === task.since) return;
  const { [task.id]: _old, ...others } = seen.tasks;
  const tasks = Object.fromEntries(
    [...Object.entries(others), [task.id, task.since] as const].slice(-MAX_KEPT),
  );
  const next = { ...seen, tasks };
  useSeenStore.setState({ seen: next });
  write(next);
}

/** For tests: as on the first run, with everything after `from` unseen. */
export function resetSeen(from: number): void {
  useSeenStore.setState({ seen: { from, tasks: {} } });
}
