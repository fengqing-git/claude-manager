// Reading what 協作 shows beyond goals and tasks (docs/crew.md): the inbox, a day's page, a goal's
// flow, waits, jobs, machines, worktrees and a task's changes. `crewEvents.ts` keeps the inbox,
// watches and jobs current; the rest is read again as it is shown.
import { useQuery } from '@tanstack/react-query';
import { useDaemon } from './DaemonProvider';
import { queryKeys } from './queryKeys';
import type { CrewDay } from './types';

const MACHINES_EVERY_MS = 10_000;
/** How long things have waited moves on by itself, and the merge queue says nothing by event. */
const FLOW_EVERY_MS = 60_000;
const MEASURING_EVERY_MS = 2_000;

/** Everything of a project that waits for the person, oldest first. */
export function useCrewInbox(project: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewInbox(project),
    queryFn: () => client.call('crew.inbox', { project }),
    enabled: project !== '',
  });
}

export function useCrewDigest(project: string, day: CrewDay, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewDigest(project, day),
    queryFn: () => client.call('crew.digest', { project, day }),
    enabled: isWanted && project !== '',
    staleTime: 0,
  });
}

/** How a goal's work flows into the work branch; `crewEvents.ts` reads it again as it moves. */
export function useCrewFlow(project: string, goal: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewFlow(project, goal),
    queryFn: () => client.call('crew.flow', { goal }),
    enabled: isWanted && project !== '' && goal !== '',
    refetchInterval: FLOW_EVERY_MS,
    refetchIntervalInBackground: false,
  });
}

export function useCrewWatches(project: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewWatches(project),
    queryFn: () => client.call('crew.watches', { project }),
    enabled: isWanted && project !== '',
  });
}

export function useCrewJobs(project: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewJobs(project),
    queryFn: () => client.call('crew.jobs', { project }),
    enabled: isWanted && project !== '',
  });
}

/** Read again every few seconds while shown: no event says it changed. */
export function useCrewMachines(project: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewMachines(project),
    queryFn: () => client.call('crew.machines', { project }),
    enabled: isWanted && project !== '',
    staleTime: 0,
    refetchInterval: MACHINES_EVERY_MS,
    refetchIntervalInBackground: false,
  });
}

export function useCrewWorktrees(project: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewWorktrees(project),
    queryFn: () => client.call('crew.worktrees', { project }),
    enabled: isWanted && project !== '',
    staleTime: 0,
    refetchInterval: (query) => (query.state.data?.isMeasuring ? MEASURING_EVERY_MS : false),
    refetchIntervalInBackground: false,
  });
}

/** The files a task changed; with `path`, that file's hunks too. */
export function useCrewTaskDiff(task: string, path?: string, isWanted = true) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.crewTaskDiff(task, path ?? ''),
    queryFn: () => client.call('crew.taskDiff', path ? { task, path } : { task }),
    enabled: isWanted && task !== '',
    staleTime: 0,
  });
}
