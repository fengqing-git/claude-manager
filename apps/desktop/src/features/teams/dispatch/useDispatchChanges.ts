// The changes automatic dispatch takes from the person (docs/team-dispatch.md): a worker's
// strengths and cost, a suggestion card decided, a task moved or pinned. Each answer goes into
// the cache at once, before its event.
import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useRef } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { upsertBy, upsertJob } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type {
  CostTier,
  TeamJob,
  TeamMemberRef,
  TeamSuggestion,
  TeamWorkerProfile,
  WorkKind,
} from '@/ipc/types';
import { workerKey } from '../model/workers';
import { CLASS_DEFAULTS } from './defaults';

/** What to change of a worker's own setting: `null` goes back to the default. */
export interface ProfilePatch {
  strengths?: WorkKind[] | null;
  cost?: CostTier | null;
}

const byWorker = (profile: TeamWorkerProfile) => workerKey(profile.worker);

/**
 * Changes to workers' profiles, sent one at a time, each built on the setting as the last one
 * left it: `teams.setProfile` replaces the whole setting, so a quick second change must not send
 * back what the first replaced. The profile shows the change at once; a refusal says why and
 * reads the list again.
 */
export function useProfileChange() {
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const latest = useRef(showError);
  latest.current = showError;
  const chain = useRef<Promise<void>>(Promise.resolve());
  return useCallback(
    (worker: TeamMemberRef, patch: ProfilePatch) => {
      const key = workerKey(worker);
      const find = () =>
        queryClient
          .getQueryData<TeamWorkerProfile[]>(queryKeys.teamProfiles)
          ?.find((one) => byWorker(one) === key);
      const before = find();
      const custom = before?.custom ?? {};
      const strengths =
        patch.strengths === undefined ? custom.strengths : (patch.strengths ?? undefined);
      const cost = patch.cost === undefined ? custom.cost : (patch.cost ?? undefined);
      const own = { ...(strengths ? { strengths } : {}), ...(cost ? { cost } : {}) };
      const params = { worker, ...own };
      if (before) {
        const { custom: _, ...rest } = before;
        const defaults = CLASS_DEFAULTS[before.class];
        const shown: TeamWorkerProfile = {
          ...rest,
          strengths: strengths ?? [...defaults.strengths],
          cost: cost ?? defaults.cost,
          ...(strengths || cost ? { custom: own } : {}),
        };
        queryClient.setQueryData<TeamWorkerProfile[]>(queryKeys.teamProfiles, (list) =>
          list ? upsertBy(list, shown, byWorker) : list,
        );
      }
      const next = chain.current.then(async () => {
        try {
          const answer = await daemon.call('teams.setProfile', params);
          queryClient.setQueryData<TeamWorkerProfile[]>(queryKeys.teamProfiles, (list) =>
            list ? upsertBy(list, answer, byWorker) : [answer],
          );
        } catch (error) {
          latest.current(error);
          void queryClient.invalidateQueries({ queryKey: queryKeys.teamProfiles });
        }
      });
      chain.current = next;
      return next;
    },
    [daemon, queryClient],
  );
}

/** Applies a suggestion card or puts it aside; the card it answers with replaces it. */
export function useActOnSuggestion() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.actOnSuggestion', {
    onSuccess(card: TeamSuggestion) {
      queryClient.setQueryData<TeamSuggestion[]>(queryKeys.teamSuggestions(card.team), (list) =>
        list ? upsertBy(list, card, (one) => one.id) : [card],
      );
    },
  });
}

/** Moves a waiting task to a role or member, pins it, or lets dispatch place it again. */
export function usePlaceTask() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.placeTask', {
    onSuccess(job: TeamJob) {
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, job),
      );
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamHandoff(job.id) });
      void queryClient.invalidateQueries({ queryKey: queryKeys.teamRelated(job.id) });
    },
  });
}
