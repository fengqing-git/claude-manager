import { useInstances } from '@/ipc/queries';
import { isOpenMove } from './moveStages';

/** How many moves of sandboxes are called off when the background service ends now. */
export function useOpenMoves(): number {
  const { data: instances } = useInstances();
  return instances?.filter((view) => isOpenMove(view.status.state)).length ?? 0;
}
