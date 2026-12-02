import { useQueries } from '@tanstack/react-query';
import { useCrewProjects } from '@/ipc/crewQueries';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewGoal } from '@/ipc/types';

/** Tasks waiting on the person, in the goals of every project. */
export function needsYouIn(goals: readonly (readonly CrewGoal[] | undefined)[]): number {
  return goals
    .flatMap((list) => list ?? [])
    .filter((goal) => goal.isArchived !== true)
    .reduce((sum, goal) => sum + goal.counts.needsYou, 0);
}

/** How many tasks wait on the person, in every project: the sidebar's badge and the Dock's. */
export function useNeedsYouCount(): number {
  const client = useDaemon();
  const { data: projects } = useCrewProjects();
  return useQueries({
    queries: (projects ?? []).map((project) => ({
      queryKey: queryKeys.crewGoals(project.id),
      queryFn: () => client.call('crew.goals', { project: project.id }),
    })),
    combine: (results) => needsYouIn(results.map((result) => result.data)),
  });
}
