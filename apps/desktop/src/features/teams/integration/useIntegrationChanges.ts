// What the person does to a goal's integration branch: land it in the folder's branch, or put a
// stopped merge back in the queue. Each answer goes into the cache at once, before its event.
import { useQueryClient } from '@tanstack/react-query';
import { upsertBy, upsertJob } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamIntegration, TeamJob } from '@/ipc/types';

const byBranch = (one: TeamIntegration) => `${one.goal}\n${one.repository}`;

/** 「合併到 <分支>」: the daemon merges the branch into the folder's own; it never pushes. */
export function useLandGoal() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.landGoal', {
    onSuccess(integration: TeamIntegration) {
      queryClient.setQueryData<TeamIntegration[] | null>(
        queryKeys.teamIntegrations(integration.team),
        (list) => upsertBy(list ?? [], integration, byBranch),
      );
    },
  });
}

/** 「再合併一次」: a merge that stopped goes back in its place in the queue. */
export function useRetryMerge() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.retryMerge', {
    onSuccess(job: TeamJob) {
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, job),
      );
    },
  });
}
