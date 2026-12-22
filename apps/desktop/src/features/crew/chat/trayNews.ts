// What came to wait for the person while the right side is put away: the tasks' button draws
// attention to it once and stays marked until they look. Kept while the app runs; what waited
// when a project was first looked at is not news.
import { useEffect, useState } from 'react';
import { create } from 'zustand';
import { needOf, type TrayEntry } from '../model/inbox';

/** By what waits (`needOf`), whether the person has had it in sight. */
type Needs = Readonly<Record<string, boolean>>;

const useNeeds = create<{ needs: Readonly<Record<string, Needs>> }>()(() => ({ needs: {} }));

/** Where the person looks now: the side, or a task in the middle, which shows what it asks. */
interface Sight {
  /** A column, or over the conversation. */
  isSideOut: boolean;
  openTask: string | undefined;
}

function isInSight(entry: TrayEntry, { isSideOut, openTask }: Sight): boolean {
  const task = entry.kind === 'task' ? entry.task.id : entry.item.task;
  return isSideOut || (task !== undefined && task === openTask);
}

/** Keeps what waits now, and as seen what is in sight; true when something came out of sight. */
function note(project: string, entries: readonly TrayEntry[], sight: Sight): boolean {
  const { [project]: before, ...others } = useNeeds.getState().needs;
  const after: Record<string, boolean> = {};
  let hasCome = false;
  for (const entry of entries) {
    const need = needOf(entry);
    after[need] = before === undefined || before[need] === true || isInSight(entry, sight);
    if (!after[need] && before?.[need] === undefined) hasCome = true;
  }
  if (JSON.stringify(before) !== JSON.stringify(after)) {
    useNeeds.setState({ needs: { ...others, [project]: after } });
  }
  return hasCome;
}

export interface TrayNews {
  /** Something waits that the person has not had in sight. */
  isUnseen: boolean;
  /** Goes up as something comes so while the page shows. */
  arrivals: number;
}

export function useTrayNews({
  project,
  entries,
  isRead,
  isSideOut,
  openTask,
}: Sight & {
  project: string;
  entries: readonly TrayEntry[];
  isRead: boolean;
}): TrayNews {
  const needs = useNeeds((state) => state.needs[project]);
  const [arrivals, setArrivals] = useState(0);
  useEffect(() => {
    if (!isRead || !note(project, entries, { isSideOut, openTask })) return;
    setArrivals((count) => count + 1);
  }, [project, entries, isRead, isSideOut, openTask]);
  const isUnseen =
    isRead &&
    needs !== undefined &&
    entries.some(
      (entry) => needs[needOf(entry)] !== true && !isInSight(entry, { isSideOut, openTask }),
    );
  return { isUnseen, arrivals };
}

/** For tests: as the app starts. */
export function resetTrayNews(): void {
  useNeeds.setState({ needs: {} });
}
