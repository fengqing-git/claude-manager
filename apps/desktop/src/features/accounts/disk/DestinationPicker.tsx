import { Check, FolderOpen, HardDrive, House } from 'lucide-react';
import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ApiError } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import styles from './DestinationPicker.module.css';
import type { Destination } from './destinations';

export interface DestinationPickerProps {
  destinations: Destination[];
  selected: string | null;
  onSelect: (key: string) => void;
  /** Picks another folder; left out where this window's computer is not the one asked. */
  onChoose?: () => void;
  isChoosing: boolean;
  /** Why the folder just picked can't be used. */
  refusal: ApiError | null;
  /** Something about the folder just picked that is no refusal. */
  note?: string;
}

/**
 * Where a sandbox goes: the places in use as rows to choose from, each with its free space, then
 * a row that picks another folder. A place that isn't connected stays listed and says so.
 */
export function DestinationPicker({
  destinations,
  selected,
  onSelect,
  onChoose,
  isChoosing,
  refusal,
  note,
}: DestinationPickerProps) {
  const { t } = useTranslation();
  const format = useFormat();
  return (
    <div className={styles.picker}>
      <div className={styles.card}>
        {destinations.length > 0 && (
          <RadioGroup
            aria-label={t('disks.move.destination')}
            value={selected}
            onChange={onSelect}
            className={styles.options}
          >
            {destinations.map((place) => (
              <Radio
                key={place.key}
                value={place.key}
                isDisabled={place.missing !== undefined}
                className={styles.option}
              >
                {({ isSelected }) => (
                  <>
                    <span className={styles.tile} aria-hidden="true">
                      {place.isDefault ? <House /> : <HardDrive />}
                    </span>
                    <span className={styles.text}>
                      <span className={styles.name}>{place.name}</span>
                      <span
                        className={styles.detail}
                        data-path={place.isDefault ? undefined : ''}
                        title={place.detail}
                      >
                        {place.detail}
                      </span>
                    </span>
                    <span className={styles.free} data-missing={place.missing ? '' : undefined}>
                      {place.missing
                        ? t(`disks.missing.${place.missing.cause}.status`)
                        : place.availableBytes !== undefined &&
                          t('disks.move.freeShort', { free: format.bytes(place.availableBytes) })}
                    </span>
                    <Check
                      className={styles.check}
                      data-on={isSelected || undefined}
                      aria-hidden="true"
                    />
                  </>
                )}
              </Radio>
            ))}
          </RadioGroup>
        )}
        {onChoose && (
          <div className={styles.other}>
            <span className={styles.tile} aria-hidden="true">
              <FolderOpen />
            </span>
            <span className={styles.name}>{t('disks.move.other')}</span>
            <Button size="small" isPending={isChoosing} onPress={onChoose}>
              {t('disks.chooseFolder')}
            </Button>
          </div>
        )}
      </div>
      <Collapse isOpen={refusal !== null || note !== undefined} gap="10px">
        {refusal ? (
          <div role="alert">
            <ErrorNotice error={refusal} />
          </div>
        ) : (
          note && (
            <p className={styles.note} role="status">
              {note}
            </p>
          )
        )}
      </Collapse>
    </div>
  );
}
