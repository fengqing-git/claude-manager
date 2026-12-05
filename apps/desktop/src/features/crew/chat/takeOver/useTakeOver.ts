import type { CrewGoal } from '@/ipc/types';
import { useGoalChange } from '../../crewMutations';
import { useRefusal } from '../../useRefusal';

/** Has the goal's lead go on in a new conversation, from the brief and what it last summed up. */
export function useTakeOver(goal: CrewGoal) {
  const open = useGoalChange('crew.openGoal');
  const refuse = useRefusal();
  const takeOver = (onDone?: () => void) =>
    open.mutate({ goal: goal.id, anew: true }, { onSuccess: onDone, onError: refuse });
  return { takeOver, isPending: open.isPending };
}
