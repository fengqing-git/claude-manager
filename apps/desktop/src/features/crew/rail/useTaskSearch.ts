// The rail's search over every goal's open tasks: what the app holds of them matches at once, the
// daemon's answer (spec, report, changed files) joins as it comes.
import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { CrewTask } from '@/ipc/types';
import { matches } from '../model/search';

const SEARCH_AFTER_MS = 200;
const MOST = 200;

/** Each project's search, kept while a found task shows in the rail's place. */
const searches = new Map<string, string | null>();

/** What is typed in the rail's search; `null` while not searching. */
export function useRailSearch(project: string): [string | null, (search: string | null) => void] {
  const [search, setSearch] = useState(() => searches.get(project) ?? null);
  const set = useCallback(
    (next: string | null) => {
      searches.set(project, next);
      setSearch(next);
    },
    [project],
  );
  return [search, set];
}

/** For tests: as on the first run. */
export function resetRailSearch(): void {
  searches.clear();
}

/** `text` once typing has paused; emptied at once. */
export function useSettled(text: string): string {
  const [settled, setSettled] = useState(text);
  useEffect(() => {
    if (text === '') {
      setSettled('');
      return;
    }
    const timer = window.setTimeout(() => setSettled(text), SEARCH_AFTER_MS);
    return () => window.clearTimeout(timer);
  }, [text]);
  return settled;
}

export function useTaskSearch(
  project: string,
  tasks: readonly CrewTask[] | undefined,
  query: string,
): { found: CrewTask[]; text: string; isPending: boolean } {
  const wanted = query.trim();
  const text = useSettled(wanted);
  const client = useDaemon();
  const { data, isFetching } = useQuery({
    queryKey: ['crewOpenSearch', project, text],
    queryFn: () => client.call('crew.tasks', { project, text, limit: MOST }),
    enabled: text !== '',
    placeholderData: keepPreviousData,
    staleTime: 5_000,
  });
  const found = useMemo(() => {
    if (wanted === '') return [];
    const known = new Set(text === '' ? [] : data?.tasks.map((task) => task.id));
    return (tasks ?? []).filter((task) => known.has(task.id) || matches(task, wanted));
  }, [tasks, data, wanted, text]);
  return { found, text, isPending: wanted !== text || isFetching };
}
