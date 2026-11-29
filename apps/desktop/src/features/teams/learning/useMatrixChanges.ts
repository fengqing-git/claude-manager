// The person sets a goal's acceptance matrix (`teams.setGoalMatrix`); the answer goes into the
// cache at once, before its `teams.goalMatrix` event.
import { useQueryClient } from '@tanstack/react-query';
import { upsertBy } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamGoalMatrix } from '@/ipc/types';

export function useSetGoalMatrix() {
  const queryClient = useQueryClient();
  return useDaemonMutation('teams.setGoalMatrix', {
    onSuccess(matrix: TeamGoalMatrix) {
      queryClient.setQueryData<TeamGoalMatrix[] | null>(
        queryKeys.teamGoalMatrices(matrix.team),
        (list) => {
          const rest = (list ?? []).filter((one) => one.goal !== matrix.goal);
          return matrix.cells.length === 0 ? rest : upsertBy(list ?? [], matrix, (one) => one.goal);
        },
      );
    },
  });
}
