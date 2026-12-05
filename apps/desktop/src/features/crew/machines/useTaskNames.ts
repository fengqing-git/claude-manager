import { useCallback, useMemo } from 'react';
import { useCrewClosedTitles, useCrewOpenTasks } from '@/ipc/crewQueries';

export interface TaskName {
  title: string;
  goal?: string;
}

/** The titles of tasks that jobs and build slots name, closed ones read only when named. */
export function useTaskNames(project: string, ids: readonly (string | undefined)[]) {
  const open = useCrewOpenTasks(project);
  const known = useMemo(
    () => new Map(open.data?.map(({ id, title, goal }) => [id, { title, goal }])),
    [open.data],
  );
  const isMissing = open.data !== undefined && ids.some((id) => id && !known.has(id));
  const closed = useCrewClosedTitles(project, isMissing);
  return useCallback(
    (id: string | undefined): TaskName | undefined => {
      if (!id) return undefined;
      const title = closed.data?.get(id);
      return known.get(id) ?? (title === undefined ? undefined : { title });
    },
    [known, closed.data],
  );
}
