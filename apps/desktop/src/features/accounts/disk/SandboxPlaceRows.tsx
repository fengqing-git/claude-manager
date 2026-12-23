import { HardDriveUpload, TriangleAlert, Undo2 } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useDiskLocations } from '@/ipc/queries';
import type { InstanceView, OldDisk } from '@/ipc/types';
import { unbroken } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { SettingsRow } from '@/ui/SettingsGroup';
import { MoveDiskSheet } from './MoveDiskSheet';
import { accountIn, placeOf } from './places';
import { RemoveOldDialog } from './RemoveOldDialog';
import styles from './SandboxPlaceRows.module.css';
import { useMoveBack } from './useMoveBack';
import { usePlaceText } from './usePlaceText';

/** What becomes of the files a move left. */
function prospectOf({ canGoBack, isUsedElsewhere }: OldDisk) {
  if (isUsedElsewhere) return 'theirs';
  return canGoBack ? 'waits' : 'retries';
}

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
  // That the row goes is seen, but not heard.
  const keep = useDaemonMutation('instance.moveDisk.keepOld', {
    onSuccess: () => announce(t('disks.old.kept')),
  });
  const oldId = useId();
  const [isRemoving, setRemoving] = useState(false);
  const [isSheetOpen, setSheetOpen] = useState(false);
  const { id: instance } = view.instance;
  const { state, sessions, oldDisk, diskMissing } = view.status;
  const isIdle = (state.kind === 'stopped' || state.kind === 'failed') && sessions === 0;
  const isMoving = state.kind === 'moving';
  // Until it has started where it is now, its old files wait for it, and it can't move on.
  const isUndecided = oldDisk?.canGoBack === true;
  // Another computer's files for good: all there is to do is to know.
  const isTheirs = oldDisk?.isUsedElsewhere === true && !isUndecided;
  const place = placeOf(places, instance);
  const path = diskMissing?.path ?? place?.path;
  const bytes = accountIn(place, instance)?.bytes;
  const where = useRef<HTMLSpanElement>(null);
  const move = useRef<HTMLButtonElement>(null);
  const goBack = useRef<HTMLButtonElement>(null);
  /** What the old files' row still offers: their deletion, and at least the row itself. */
  const offered = !oldDisk || isMoving ? 0 : oldDisk.isUsedElsewhere ? 1 : 2;
  const wasOffered = useRef(offered);
  // The button that was pressed goes, alone or with its row: the keyboard goes on from the one
  // before it, or from where the sandbox is while none can be pressed there.
  useEffect(() => {
    if (isRemoving) return;
    if (offered < wasOffered.current && document.activeElement === document.body) {
      const buttons = [goBack.current, move.current];
      const before = buttons.find((button) => button?.disabled === false) ?? where.current;
      before?.focus({ preventScroll: true });
    }
    wasOffered.current = offered;
  }, [offered, isRemoving]);

  return (
    <>
      <SettingsRow
        label={t('disks.account.label')}
        description={
          <span ref={where} tabIndex={-1} className={styles.lines}>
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
          labelId={`${oldId}-left`}
          description={
            <span className={styles.lines}>
              <span id={`${oldId}-prospect`}>{t(`disks.old.${prospectOf(oldDisk)}`)}</span>
              {oldDisk.isUsedElsewhere && oldDisk.canGoBack && (
                <span>{t('disks.old.theirsBack')}</span>
              )}
              {back.error && <ErrorNotice error={back.error} instanceId={instance} />}
              {isTheirs && keep.error && (
                <div role="alert">
                  <ErrorNotice error={toApiError(keep.error)} instanceId={instance} />
                </div>
              )}
            </span>
          }
        >
          <span className={styles.buttons}>
            {oldDisk.canGoBack && (
              <Button
                ref={goBack}
                size="small"
                icon={<Undo2 />}
                isDisabled={!isIdle}
                isPending={back.isPending}
                onPress={back.start}
              >
                {t('disks.move.back')}
              </Button>
            )}
            {!oldDisk.isUsedElsewhere && (
              <Button
                size="small"
                tone="danger"
                isDisabled={back.isPending}
                onPress={() => setRemoving(true)}
              >
                {t('disks.old.delete')}
              </Button>
            )}
            {isTheirs && (
              <Button
                size="small"
                aria-describedby={`${oldId}-left ${oldId}-prospect`}
                isPending={keep.isPending}
                onPress={() => keep.mutate({ instance })}
              >
                {t('disks.old.gotIt')}
              </Button>
            )}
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
