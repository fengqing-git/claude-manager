import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { upsertJob } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { MoveTeamTask, SetTeamFactory, TeamJob, TeamSettings } from '@/ipc/types';
import { movedLocally } from './orderModel';

type JobMethod = 'team.update' | 'team.accept' | 'team.sendBack' | 'team.reassign' | 'team.retry';

/** Changes a task; the answer replaces it in the list at once. */
export function useTaskChange<M extends JobMethod>(
  method: M,
  options: { onError?: (error: Error) => void; onSuccess?: (job: TeamJob) => void } = {},
) {
  const queryClient = useQueryClient();
  return useDaemonMutation(method, {
    onError: options.onError,
    onSuccess(result) {
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, result),
      );
      options.onSuccess?.(result);
    },
  });
}

/**
 * Runs or pauses a main account's dispatching. The switch moves at once and goes back if the
 * daemon refuses.
 */
export function useSetFactory(options: { onError?: (error: Error) => void } = {}) {
  const client = useDaemon();
  const queryClient = useQueryClient();
  return useMutation<TeamSettings, Error, SetTeamFactory, { previous: TeamSettings | undefined }>({
    mutationKey: ['team.setFactory'],
    mutationFn: (params) => client.call('team.setFactory', params),
    async onMutate({ instance, running }) {
      const key = queryKeys.team(instance);
      await queryClient.cancelQueries({ queryKey: key });
      const previous = queryClient.getQueryData<TeamSettings>(key);
      if (previous) {
        queryClient.setQueryData<TeamSettings>(key, { ...previous, factoryRunning: running });
      }
      return { previous };
    },
    onError(error, { instance }, context) {
      if (context?.previous) queryClient.setQueryData(queryKeys.team(instance), context.previous);
      options.onError?.(error);
    },
    onSuccess(result) {
      queryClient.setQueryData(queryKeys.team(result.instance), result);
    },
  });
}

/**
 * Moves a task in the queue. The list takes the new order at once, so the row lands where it
 * was dropped, and goes back if the daemon refuses.
 */
export function useMoveTask(options: { onError?: (error: Error) => void } = {}) {
  const client = useDaemon();
  const queryClient = useQueryClient();
  return useMutation<TeamJob, Error, MoveTeamTask, { previous: TeamJob[] | undefined }>({
    mutationKey: ['team.move'],
    mutationFn: (params) => client.call('team.move', params),
    async onMutate({ job, priority, before }) {
      await queryClient.cancelQueries({ queryKey: queryKeys.teamJobs });
      const previous = queryClient.getQueryData<TeamJob[]>(queryKeys.teamJobs);
      queryClient.setQueryData<TeamJob[]>(queryKeys.teamJobs, (list) => {
        const moved = list?.find((entry) => entry.id === job);
        return list && movedLocally(list, job, priority ?? moved?.priority ?? 'normal', before);
      });
      return { previous };
    },
    onError(error, _params, context) {
      if (context?.previous) queryClient.setQueryData(queryKeys.teamJobs, context.previous);
      options.onError?.(error);
    },
    onSuccess(result) {
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, result),
      );
    },
  });
}
