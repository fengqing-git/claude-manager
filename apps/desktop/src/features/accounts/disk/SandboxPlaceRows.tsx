import { HardDriveUpload, TriangleAlert, Undo2 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useDiskLocations } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { unbroken } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { MoveDiskSheet } from './MoveDiskSheet';
import { accountIn, placeOf } from './places';
import { RemoveOldDialog } from './RemoveOldDialog';
import styles from './SandboxPlaceRows.module.css';
import { useMoveBack } from './useMoveBack';
import { usePlaceText } from './usePlaceText';

/**
 * Where the account's sandbox is, with the way to move it, and, after a move, what is still at
 * the old place until the account has started at the new one.
 */
export function SandboxPlaceRows({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const text = usePlaceText();
  const { data: places } = useDiskLocations();
  const back = useMoveBack(view);
  const [isRemoving, setRemoving] = useState(false);
  const [isSheetOpen, setSheetOpen] = useState(false);
  const { id: instance } = view.instance;
  const { state, sessions, oldDisk, diskMissing } = view.status;
  const isIdle = (state.kind === 'stopped' || state.kind === 'failed') && sessions === 0;
  const isMoving = state.kind === 'moving';
  // Until it has started where it is now, its old files wait for it, and it can't move on.
  const isUndecided = oldDisk?.canGoBack === true;
  const place = placeOf(places, instance);
  const path = diskMissing?.path ?? place?.path;
  const bytes = accountIn(place, instance)?.bytes;
  const move = useRef<HTMLButtonElement>(null);
  const hasOld = Boolean(oldDisk) && !isMoving;
  const hadOld = useRef(hasOld);
  // The old files' row goes with the button that was pressed: the keyboard goes on from above it.
  useEffect(() => {
    if (hadOld.current && !hasOld && document.activeElement === document.body) {
      move.current?.focus({ preventScroll: true });
    }
    hadOld.current = hasOld;
  }, [hasOld]);

  return (
    <>
      <SettingsRow
        label={t('disks.account.label')}
        description={
          <span className={styles.lines}>
            <span className={styles.place}>
              {isMoving
                ? text.moving(state.to)
                : path === undefined
                  ? // Kept, so the row is as high before the answer as after it.
                    '\u00a0'
                  : bytes === undefined
                    ? text.name(path)
                    : t('disks.size', {
                        path: text.name(path),
                        size: unbroken(format.bytes(bytes)),
                      })}
            </span>
            {diskMissing ? (
              <span className={styles.missing}>
                <TriangleAlert aria-hidden="true" />
                {t(`disks.missing.${diskMissing.cause}.status`)}
              </span>
            ) : isMoving ? null : !isIdle ? (
              <span>{t('accountTransfer.stopFirst')}</span>
            ) : (
              isUndecided && <span>{t('disks.account.startFirst')}</span>
            )}
          </span>
        }
      >
        {isMoving ? (
          <Button size="small" onPress={() => setSheetOpen(true)}>
            {t('disks.move.showProgress')}
          </Button>
        ) : (
          <Button
            ref={move}
            size="small"
            icon={<HardDriveUpload />}
            isDisabled={!isIdle || diskMissing !== undefined || isUndecided}
            onPress={() => setSheetOpen(true)}
          >
            {t('disks.move.open')}
          </Button>
        )}
      </SettingsRow>
      {oldDisk && !isMoving && (
        <SettingsRow
          label={t('disks.old.left', { size: format.bytes(oldDisk.bytes) })}
          description={
            <span className={styles.lines}>
              <span>{t(oldDisk.canGoBack ? 'disks.old.waits' : 'disks.old.retries')}</span>
              {back.error && <ErrorNotice error={back.error} instanceId={instance} />}
            </span>
          }
        >
          <span className={styles.buttons}>
            {oldDisk.canGoBack && (
              <Button
                size="small"
                icon={<Undo2 />}
                isDisabled={!isIdle}
                isPending={back.isPending}
                onPress={back.start}
              >
                {t('disks.move.back')}
              </Button>
            )}
            <Button
              size="small"
              tone="danger"
              isDisabled={back.isPending}
              onPress={() => setRemoving(true)}
            >
              {t('disks.old.delete')}
            </Button>
          </span>
        </SettingsRow>
      )}
      {isSheetOpen && <MoveDiskSheet isOpen onOpenChange={setSheetOpen} instanceId={instance} />}
      {isRemoving && oldDisk && (
        <RemoveOldDialog isOpen onOpenChange={setRemoving} instance={instance} oldDisk={oldDisk} />
      )}
    </>
  );
}
