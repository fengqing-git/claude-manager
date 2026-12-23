import { useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonEvents } from '@/ipc/DaemonProvider';
import { useDaemonMutation } from '@/ipc/mutations';
import type { ApiError, InstanceState, InstanceView } from '@/ipc/types';
import type { Destination } from './destinations';
import type { MoveTrouble } from './moveEnds';
import { canCallOff } from './moveStages';
import { useDiskError } from './useDiskError';

type Moving = Extract<InstanceState, { kind: 'moving' }>;

/**
 * One account's move as its sheet follows it: from the press, or from wherever it is when the
 * sheet opens, until the daemon tells how it ended. The account's state and that end are told
 * apart, in either order, so neither alone says what to show. `trouble` is what went wrong with
 * the last move, when the sheet is opened for that.
 */
export function useMoveSheet(
  { instance, status }: InstanceView,
  close: () => void,
  trouble?: MoveTrouble,
) {
  const showError = useErrorToast();
  const readError = useDiskError();
  const { id } = instance;
  const moving = status.state.kind === 'moving' ? status.state : null;
  const [isFollowing, setFollowing] = useState(moving !== null);
  /** The end was told, perhaps while the state still says `moving`. */
  const [hasEnded, setEnded] = useState(false);
  /** The last word about the move, for the moment between the state's change and the end. */
  const [last, setLast] = useState<Moving | null>(moving);
  /** Where the move just asked for goes, until the account's own state says so. */
  const [asked, setAsked] = useState('');
  const [error, setError] = useState<ApiError | null>(() =>
    trouble?.kind === 'failed' ? readError(trouble.error) : null,
  );
  const [startError, setStartError] = useState<ApiError | null>(
    trouble?.kind === 'startFailed' ? trouble.error : null,
  );

  if (moving && moving !== last) setLast(moving);
  if (moving && !isFollowing && !hasEnded) setFollowing(true);
  if (!moving && hasEnded) setEnded(false);

  const move = useDaemonMutation('instance.moveDisk', {
    onError: (failure) => {
      setFollowing(false);
      setError(readError(failure));
    },
  });
  const cancel = useDaemonMutation('instance.moveDisk.cancel', {
    onError: (failure) => showError(failure, { instanceId: id }),
  });

  /** The account's state may say `moving` a moment longer. */
  const stopFollowing = () => {
    setFollowing(false);
    setEnded(true);
  };

  useDaemonEvents((event) => {
    if (event.event === 'snapshot') {
      // Its end may have been told while the connection was away.
      const now = event.data.instances.find((view) => view.instance.id === id);
      if (now?.status.state.kind !== 'moving' && !move.isPending) setFollowing(false);
      return;
    }
    if (event.event !== 'instance.moveDisk.ended' || event.data.instance !== id) return;
    const { outcome } = event.data;
    stopFollowing();
    cancel.reset();
    if (outcome.kind === 'failed') setError(readError(outcome.error));
    else if (outcome.kind === 'startFailed') setStartError(outcome.error);
    else close();
  });

  const shown = moving ?? last;
  return {
    /** The move under way, or null while there is none to follow. */
    run: isFollowing
      ? {
          to: shown?.to ?? asked,
          stage: shown?.stage,
          stages: shown?.stages,
          canCancel: !shown || canCallOff(shown.stage),
          isCancelling: cancel.isPending || cancel.isSuccess,
          cancel: () => cancel.mutate({ instance: id }),
        }
      : null,
    /** Why the last move didn't happen; the account is where it was. */
    error,
    /** The account moved, then couldn't start there. */
    startError,
    begin: ({ path, target }: Destination) => {
      setError(null);
      setStartError(null);
      setLast(null);
      setAsked(path);
      setFollowing(true);
      move.mutate({ instance: id, to: target });
    },
    /** For going back, whose answer alone says that it failed. */
    stopFollowing,
  };
}
