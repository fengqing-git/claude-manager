import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { diskName } from '@/i18n/diskText';
import type { ApiError, InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { DestinationPicker } from './DestinationPicker';
import styles from './MoveDiskSheet.module.css';
import { PlaceWarnings } from './PlaceWarnings';
import type { MoveChoice } from './useMoveChoice';

interface Props {
  instanceId: InstanceId;
  choice: MoveChoice;
  /** Stopped, with no conversation open: the only way a sandbox can move. */
  isIdle: boolean;
  error: ApiError | null;
}

/** Where to, whether it fits, and what will happen. */
export function MoveForm({ instanceId, choice, isIdle, error }: Props) {
  const { t } = useTranslation();
  const format = useFormat();
  // The folders this window can pick are this computer's, not the linked one's.
  const isLinked = useLinkedWindow() !== null;
  const { chosen, space, check } = choice;
  const sizes = space && { need: format.bytes(space.need), free: format.bytes(space.free) };
  return (
    <div className={styles.form}>
      <DestinationPicker
        destinations={choice.list}
        selected={chosen?.key ?? null}
        onSelect={choice.select}
        onChoose={isLinked ? undefined : () => void choice.choose()}
        isChoosing={choice.isChoosing}
        refusal={choice.refusal}
        note={choice.isAlreadyThere ? t('disks.move.same') : undefined}
      />
      {check && <PlaceWarnings check={check} />}
      <div className={styles.facts}>
        {chosen && sizes && (
          <p data-tone={space?.isShort ? 'danger' : undefined} role="status">
            {space?.isShort
              ? t('disks.refusal.notEnoughSpace', sizes)
              : t('disks.space', { ...sizes, drive: diskName(chosen.path, t) })}
          </p>
        )}
        <p>{t(isIdle ? 'disks.move.note' : 'accountTransfer.stopFirst')}</p>
      </div>
      {error && (
        <div role="alert">
          <ErrorNotice error={error} detail={error.params?.detail} instanceId={instanceId} />
        </div>
      )}
    </div>
  );
}
