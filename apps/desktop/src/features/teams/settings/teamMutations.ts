import { type UseMutationOptions, useMutation, useQueryClient } from '@tanstack/react-query';
import { useCallback, useRef } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { upsertBy } from '@/ipc/events';
import type { ParamsOf, ResultOf } from '@/ipc/methods';
import { queryKeys } from '@/ipc/queryKeys';
import type { Team } from '@/ipc/types';

/** The team methods that answer with the whole team. */
export type TeamChange =
  | 'teams.update'
  | 'teams.addRole'
  | 'teams.updateRole'
  | 'teams.removeRole'
  | 'teams.moveRole'
  | 'teams.setRoleImage'
  | 'teams.setMembers'
  | 'teams.setRoleKinds'
  | 'teams.setDispatchPolicy';

type Options<M extends TeamChange> = Omit<
  UseMutationOptions<ResultOf<M>, Error, ParamsOf<M>>,
  'mutationFn' | 'mutationKey'
>;

/** Writes the team it answers with into the list at once, ahead of `teams.changed`. */
export function writeTeam(client: ReturnType<typeof useQueryClient>, team: Team): void {
  client.setQueryData<Team[]>(queryKeys.teams, (list) =>
    list ? upsertBy(list, team, (entry) => entry.id) : list,
  );
}

/** A change to a team; errors are `DaemonError`s. */
export function useTeamChange<M extends TeamChange>(method: M, options: Options<M> = {}) {
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  return useMutation<ResultOf<M>, Error, ParamsOf<M>>({
    ...options,
    mutationKey: [method],
    mutationFn: (params) => daemon.call(method, params),
    onSuccess(team, ...rest) {
      writeTeam(queryClient, team as Team);
      return options.onSuccess?.(team, ...rest);
    },
  });
}

/**
 * Changes to one team sent one at a time, each built from the team as it is when its turn
 * comes: a switch flipped while the last change was on its way does not send back what that
 * change replaced. A refused change says why — where it was made when `onError` takes it,
 * else in a toast; the next goes on from what the team has.
 */
export function useQueuedTeamChange() {
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const latest = useRef(showError);
  latest.current = showError;
  const chain = useRef<Promise<void>>(Promise.resolve());
  return useCallback(
    <M extends TeamChange>(
      method: M,
      team: string,
      build: (team: Team) => ParamsOf<M> | null,
      /** Says the refusal where it belongs; false leaves it to a toast. */
      onError?: (error: unknown) => boolean,
    ) => {
      const next = chain.current.then(async () => {
        const current = queryClient
          .getQueryData<Team[]>(queryKeys.teams)
          ?.find((entry) => entry.id === team);
        const params = current ? build(current) : null;
        if (!params) return;
        try {
          writeTeam(queryClient, (await daemon.call(method, params)) as Team);
        } catch (error) {
          if (!onError?.(error)) latest.current(error);
        }
      });
      chain.current = next;
      return next;
    },
    [daemon, queryClient],
  );
}
