// Changes the 協作 page makes; each answer goes into the cache at once, before its event.
import { useQueryClient } from '@tanstack/react-query';
import { upsertBy, upsertJob } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { Team, TeamGoal, TeamJob, TeamWorkerView } from '@/ipc/types';
import { workerKey } from './model/workers';

export function useCreateTeam() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.create', {
    onSuccess(team) {
      queryClient.setQueryData<Team[]>(queryKeys.teams, (list) =>
        list ? upsertBy(list, team, (one) => one.id) : list,
      );
    },
  });
}

function useGoalChange<M extends 'teams.startGoal' | 'teams.openGoal' | 'teams.updateGoal'>(
  method: M,
) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    onSuccess(result) {
      const goal = result as TeamGoal;
      queryClient.setQueryData<TeamGoal[]>(queryKeys.teamGoals(goal.team), (list) =>
        list ? upsertBy(list, goal, (one) => one.id) : [goal],
      );
    },
  });
}

export const useStartGoal = () => useGoalChange('teams.startGoal');
export const useOpenGoal = () => useGoalChange('teams.openGoal');
export const useUpdateGoal = () => useGoalChange('teams.updateGoal');

export function useHoldWorker() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.holdWorker', {
    onSuccess(view) {
      queryClient.setQueryData<TeamWorkerView[]>(queryKeys.teamWorkers, (list) =>
        list ? upsertBy(list, view, (one) => workerKey(one.worker)) : list,
      );
    },
  });
}

/** Pauses, resumes, cancels or hands a task on; the answer replaces it in the list. */
export function useJobAction<
  M extends 'team.pause' | 'team.resume' | 'team.cancel' | 'team.reassign',
>(method: M, options: { onError?: (error: Error) => void } = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    onError: options.onError,
    onSuccess(result) {
      const job = result as TeamJob;
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, job),
      );
      // Who works on it, and who would next, may have changed with it.
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamHandoff(job.id) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamRelated(job.id) });
    },
  });
}
