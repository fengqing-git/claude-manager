import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceId, InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import styles from './MoveDiskSheet.module.css';
import { MoveForm } from './MoveForm';
import { MoveProgress } from './MoveProgress';
import { MoveStartFailed } from './MoveStartFailed';
import type { MoveTrouble } from './moveEnds';
import { useOpenMoveSheet } from './openMoveSheets';
import { useMoveBack } from './useMoveBack';
import { useMoveChoice } from './useMoveChoice';
import { useMoveSheet } from './useMoveSheet';
import { usePlaceText } from './usePlaceText';

export interface MoveDiskSheetProps extends ModalProps {
  instanceId: InstanceId;
  /** What went wrong with the last move, when the sheet opens to say so. */
  trouble?: MoveTrouble;
}

/**
 * Moving an account's sandbox to another place: where to, then how it goes, then what is left to
 * decide when the account couldn't start there. Closed, the move goes on; opened again, the
 * sheet shows where it is. A move that ends well closes the sheet, and a toast says so.
 */
export function MoveDiskSheet({ instanceId, ...props }: MoveDiskSheetProps) {
  const view = useInstanceById(instanceId);
  // The account as it was, while the sheet closes over one that was just deleted.
  const [first] = useState(view);
  const shown = view ?? first;
  return shown ? <MoveSheet {...props} view={shown} /> : null;
}

function MoveSheet({
  view,
  trouble,
  ...props
}: Omit<MoveDiskSheetProps, 'instanceId'> & { view: InstanceView }) {
  const { t } = useTranslation();
  const places = usePlaceText();
  const choice = useMoveChoice(view);
  const { id: instance, name } = view.instance;
  const { state, sessions, oldDisk } = view.status;
  const close = () => props.onOpenChange(false);
  const { run, error, startError, begin, stopFollowing } = useMoveSheet(view, close, trouble);
  const back = useMoveBack(view, { onDone: close, onFailed: stopFollowing });
  useOpenMoveSheet(instance, props.isOpen);

  // Until it has started where it is now, the account can only go back.
  const isDeciding = !run && (startError !== null || oldDisk?.canGoBack === true);
  const isIdle = (state.kind === 'stopped' || state.kind === 'failed') && sessions === 0;
  const { chosen, space, place } = choice;
  const canMove = isIdle && chosen !== undefined && !space?.isShort && !choice.isChoosing;

  const footer = run ? (
    <div key="running" className={styles.buttons}>
      {run.canCancel && (
        <Button isPending={run.isCancelling} isDisabled={!run.stage} onPress={run.cancel}>
          {t(run.isCancelling ? 'disks.move.cancelling' : 'disks.move.cancel')}
        </Button>
      )}
      <Button variant="primary" autoFocus onPress={close}>
        {t('disks.move.background')}
      </Button>
    </div>
  ) : isDeciding ? (
    <div key="deciding" className={styles.buttons}>
      <Button isDisabled={back.isPending} onPress={close}>
        {t('disks.move.keep')}
      </Button>
      <Button
        variant="primary"
        autoFocus
        isPending={back.isPending}
        isDisabled={!oldDisk?.canGoBack || !isIdle}
        onPress={back.start}
      >
        {t('disks.move.back')}
      </Button>
    </div>
  ) : (
    <div key="choosing" className={styles.buttons}>
      <Button onPress={close}>{t('common.cancel')}</Button>
      <Button
        variant="primary"
        // Coming back from a move that failed, the button pressed before is gone.
        autoFocus={error !== null}
        isDisabled={!canMove}
        onPress={() => chosen && begin(chosen)}
      >
        {t('disks.move.start')}
      </Button>
    </div>
  );

  return (
    <Sheet
      {...props}
      size="small"
      title={t('disks.move.title', { name })}
      description={!run && !isDeciding && place ? places.now(place.path) : undefined}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      footer={footer}
    >
      {run ? (
        <MoveProgress
          instance={instance}
          subject={places.to(run.to)}
          stage={run.stage}
          stages={run.stages}
        />
      ) : isDeciding ? (
        <MoveStartFailed view={view} error={startError} backError={back.error} />
      ) : (
        <MoveForm instanceId={instance} choice={choice} isIdle={isIdle} error={error} />
      )}
    </Sheet>
  );
}
