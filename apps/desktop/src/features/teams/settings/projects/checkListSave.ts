// Saving a folder's check list: each change sends the whole list, built from the list as the team
// has it when its turn comes, one at a time — a pick changed while a move is on its way never
// sends back what the move replaced.
import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useRef } from 'react';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, Team, TeamCheckDef, TeamsProject } from '@/ipc/types';
import { type ListRefusal, refusalOf } from './checkListModel';
import { projectOf, useSetCheckList } from './checksAdapter';

export type SaveOutcome =
  | { kind: 'saved'; sent: TeamCheckDef[] }
  /** The change no longer applies to the list as it is now: nothing was sent. */
  | { kind: 'skipped' }
  | { kind: 'refused'; refusal: ListRefusal; sent: TeamCheckDef[] }
  | { kind: 'failed'; error: ApiError };

export function useCheckListSave(team: Team, folder: string) {
  const queryClient = useQueryClient();
  const set = useSetCheckList(team);
  const mutate = useRef(set.mutateAsync);
  mutate.current = set.mutateAsync;
  const chain = useRef<Promise<unknown>>(Promise.resolve());

  /** The folder's checks as the team has them now, not as a render saw them. */
  const latest = useCallback(
    (): TeamCheckDef[] =>
      projectOf(queryClient.getQueryData<TeamsProject[]>(queryKeys.teamsProjects(team.id)), folder)
        ?.checks ?? [],
    [queryClient, team.id, folder],
  );

  const save = useCallback(
    (build: (now: TeamCheckDef[]) => TeamCheckDef[] | null): Promise<SaveOutcome> => {
      const run = chain.current.then(async (): Promise<SaveOutcome> => {
        const sent = build(latest());
        if (!sent) return { kind: 'skipped' };
        try {
          await mutate.current({ folder, checks: sent });
          return { kind: 'saved', sent };
        } catch (error) {
          const apiError = toApiError(error);
          const refusal = refusalOf(apiError);
          return refusal ? { kind: 'refused', refusal, sent } : { kind: 'failed', error: apiError };
        }
      });
      chain.current = run;
      return run;
    },
    [latest, folder],
  );

  return { save, latest, isSaving: set.isPending };
}
