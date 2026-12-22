import type { TFunction } from 'i18next';
import { CircleAlert } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { describeDiskMissing, diskName } from '@/i18n/diskText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useDiskLocations, useDiskUsage, useInstances } from '@/ipc/queries';
import type {
  DiskLocations,
  DiskPlaceAccount,
  DiskPlaceView,
  DiskTarget,
  InstanceId,
  InstanceView,
} from '@/ipc/types';
import { shareMacDisk } from '@/lib/diskPlaces';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './MoveExistingDialog.module.css';

/** The place new accounts' sandboxes go to. */
export function newAccountsPlace(locations: DiskLocations): DiskPlaceView {
  return (
    locations.locations.find((place) => place.id === locations.newAccounts) ?? locations.default
  );
}

export interface AccountElsewhere {
  view: InstanceView;
  disk: DiskPlaceAccount;
  /** The place its sandbox is in now. */
  place: DiskPlaceView;
}

/** The accounts whose sandboxes are not where new accounts' go, in the order of `instances`. */
export function accountsElsewhere(
  locations: DiskLocations,
  instances: readonly InstanceView[],
): AccountElsewhere[] {
  const target = newAccountsPlace(locations);
  const found = new Map<InstanceId, Pick<AccountElsewhere, 'disk' | 'place'>>();
  for (const place of [locations.default, ...locations.locations]) {
    if (place === target) continue;
    for (const disk of place.accounts) found.set(disk.instance, { disk, place });
  }
  return instances.flatMap((view) => {
    const at = found.get(view.instance.id);
    return at && view.status.state.kind !== 'deleting' ? [{ view, ...at }] : [];
  });
}

/** Why an account can't move now, in a few words; null when it can. */
function blockedText({ view, place }: AccountElsewhere, t: TFunction): string | null {
  const { state, sessions, diskMissing } = view.status;
  if (state.kind === 'moving') return t('status.moving');
  const missing = place.missing ?? diskMissing;
  if (missing) return t(`disks.missing.${missing.cause}.status`);
  const isIdle = (state.kind === 'stopped' || state.kind === 'failed') && sessions === 0;
  return isIdle ? null : t('disks.moveExisting.stopFirst');
}

/** The room an account takes at `target`: none where it moves without a copy. */
function neededAt(target: DiskPlaceView, { disk, place }: AccountElsewhere): number {
  if (shareMacDisk(place.path, target.path)) return 0;
  return disk.neededBytes ?? disk.bytes ?? 0;
}

/** The size of an account in a place that can't be reached, which doesn't say it itself. */
function MeasuredSize({ instance }: { instance: InstanceId }) {
  const format = useFormat();
  const { data } = useDiskUsage();
  const bytes = data?.accounts.find((account) => account.instance === instance)?.linux;
  return bytes ? <span className={styles.size}>{format.bytes(bytes)}</span> : null;
}

/**
 * Offered once new accounts' sandboxes go somewhere else: the accounts still elsewhere, to move
 * there too. Those chosen are queued in the list's order and move one at a time; 「以後再說」 moves
 * nothing. The list scrolls by itself, so the title and the buttons stay in view.
 */
export function MoveExistingDialog(props: ModalProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const client = useDaemon();
  const showError = useErrorToast();
  const id = useId();
  const { data: locations } = useDiskLocations();
  const { data: instances } = useInstances();
  // Whatever can move is chosen, until the person says otherwise.
  const [picked, setPicked] = useState<ReadonlySet<InstanceId> | null>(null);
  if (!locations || !instances) return null;

  const target = newAccountsPlace(locations);
  const rows = accountsElsewhere(locations, instances).map((account) => ({
    ...account,
    id: account.view.instance.id,
    blocked: blockedText(account, t),
  }));
  const movable = rows.filter((row) => row.blocked === null);
  const chosen = movable.filter((row) => picked === null || picked.has(row.id));
  const chosenIds = new Set(chosen.map((row) => row.id));
  const toggle = (instance: InstanceId, on: boolean) => {
    const next = new Set(chosenIds);
    if (on) next.add(instance);
    else next.delete(instance);
    setPicked(next);
  };

  const needed = chosen.reduce((sum, account) => sum + neededAt(target, account), 0);
  const available = target.availableBytes;
  const isShort = available !== undefined && needed > available;
  const space = () => {
    if (target.missing) return describeDiskMissing(target.missing.cause, target.path, t).title;
    if (available === undefined) return null;
    const need = format.bytes(needed);
    const free = format.bytes(available);
    const drive = diskName(target.path, t);
    if (needed === 0) return t('disks.free', { path: drive, free });
    return t('disks.space', { need, drive, free });
  };
  const isBlocked = isShort || target.missing !== undefined;

  // One request after another: each account's turn comes in the order the list shows.
  const start = async () => {
    const to: DiskTarget = target.id ? { kind: 'location', id: target.id } : { kind: 'default' };
    let queued = 0;
    for (const { id: instance } of chosen) {
      try {
        await client.call('instance.moveDisk', { instance, to });
        queued += 1;
      } catch (error) {
        showError(error, { instanceId: instance });
      }
    }
    if (queued > 0) {
      showToast({ title: t('disks.moveExisting.started', { count: queued }), tone: 'success' });
    }
  };

  return (
    <Sheet
      {...props}
      size="small"
      title={t('disks.moveExisting.title')}
      description={t('disks.moveExisting.body')}
      footer={(close) => (
        <div className={styles.footer}>
          <p
            id={`${id}-space`}
            className={styles.space}
            data-tone={isBlocked ? 'danger' : undefined}
            role="status"
          >
            {isBlocked && <CircleAlert aria-hidden="true" />}
            <span>{space()}</span>
          </p>
          <div className={styles.buttons}>
            <Button onPress={close} autoFocus>
              {t('disks.moveExisting.later')}
            </Button>
            <Button
              variant="primary"
              aria-describedby={`${id}-space`}
              isDisabled={chosen.length === 0 || isBlocked}
              onPress={() => {
                close();
                void start();
              }}
            >
              {t('disks.moveExisting.move', { count: chosen.length })}
            </Button>
          </div>
        </div>
      )}
    >
      <div className={styles.body}>
        {movable.length > 1 && (
          <Checkbox
            className={styles.all}
            isSelected={chosen.length === movable.length}
            isIndeterminate={chosen.length > 0 && chosen.length < movable.length}
            onChange={(on) => setPicked(new Set(on ? movable.map((row) => row.id) : []))}
          >
            {t('disks.moveExisting.all')}
          </Checkbox>
        )}
        <ul className={styles.accounts} aria-label={t('disks.moveExisting.accounts')}>
          {rows.map(({ id: instance, view, disk, blocked }) => (
            <li key={instance} className={styles.account}>
              <Checkbox
                className={styles.check}
                isSelected={chosenIds.has(instance)}
                isDisabled={blocked !== null}
                onChange={(on) => toggle(instance, on)}
                aria-describedby={`${id}-${instance}`}
              >
                <span className={styles.who}>
                  <AccountAvatar instance={view.instance} />
                  <span className={styles.name} title={view.instance.name}>
                    {view.instance.name}
                  </span>
                </span>
              </Checkbox>
              <span id={`${id}-${instance}`} className={styles.facts}>
                {blocked && <span className={styles.note}>{blocked}</span>}{' '}
                {disk.bytes === undefined ? (
                  <MeasuredSize instance={instance} />
                ) : (
                  <span className={styles.size}>{format.bytes(disk.bytes)}</span>
                )}
              </span>
            </li>
          ))}
        </ul>
      </div>
    </Sheet>
  );
}
