import { FolderOpen, TriangleAlert } from 'lucide-react';
import { useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  accountsElsewhere,
  MoveExistingDialog,
  newAccountsPlace,
} from '@/features/accounts/disk/MoveExistingDialog';
import { PlaceConfirmDialog } from '@/features/accounts/disk/PlaceConfirmDialog';
import { placeWarnings } from '@/features/accounts/disk/PlaceWarnings';
import { useDiskError } from '@/features/accounts/disk/useDiskError';
import { useFolderCheck } from '@/features/accounts/disk/useFolderCheck';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDiskLocationMutation } from '@/ipc/mutations';
import { useDiskLocations, useInstances } from '@/ipc/queries';
import type { ApiError, DiskFolderCheck, DiskPlaceView, DiskTarget } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { plainPath, tildePath } from '@/lib/paths';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { announce } from '@/ui/LiveRegion';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './StorageGroup.module.css';
import common from './settings.module.css';

interface Accepted {
  folder: string;
  check: DiskFolderCheck;
}

/** A place known already keeps its id; a folder's place is made when it is chosen. */
function targetOf({ folder, check }: Accepted): DiskTarget {
  return check.existing
    ? { kind: 'location', id: check.existing }
    : { kind: 'folder', path: folder };
}

// Stand for the path and the disk's state in a translated line, as each is set in its own way.
const PATH = '\uE000';
const STATE = '\uE001';

/** Where new accounts go, with the room its disk has, or that the disk can't be reached. */
function PlaceLine({ place }: { place: DiskPlaceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { missing, availableBytes } = place;
  const line = () => {
    if (missing) return t('disks.size', { path: PATH, size: STATE });
    if (availableBytes === undefined) return PATH;
    return t('disks.free', { path: PATH, free: format.bytes(availableBytes) });
  };
  return (
    <span className={styles.place} title={plainPath(place.path)}>
      {line()
        .split(/([\uE000\uE001])/)
        .filter(Boolean)
        .map((part) => {
          if (part === PATH) {
            return (
              <span key={part} className={place.id && common.mono}>
                {place.id ? tildePath(place.path) : t('disks.defaultPlace')}
              </span>
            );
          }
          if (part === STATE && missing) {
            return (
              <span key={part} className={classNames(common.warning, styles.missing)}>
                <TriangleAlert aria-hidden="true" />
                {t(`disks.missing.${missing.cause}.status`)}
              </span>
            );
          }
          return (
            <span key={part} className={styles.rest}>
              {part}
            </span>
          );
        })}
    </span>
  );
}

/**
 * Where new accounts' sandboxes go. A folder the person picks is looked at first: one that can't
 * hold sandboxes says why under the row, one with something to know asks once. Afterwards the
 * accounts that are elsewhere are offered to move there too; they stay where they are otherwise.
 */
export function StorageGroup() {
  const { t, i18n } = useTranslation();
  const labelId = useId();
  const { data: locations, isPending } = useDiskLocations({ fresh: true });
  const { data: instances } = useInstances();
  const folder = useFolderCheck();
  const showError = useErrorToast();
  const readError = useDiskError();
  const setDefault = useDiskLocationMutation('diskLocation.setDefault');
  const changeButton = useRef<HTMLButtonElement>(null);
  const [problem, setProblem] = useState<ApiError | null>(null);
  // Kept while its dialog closes, so the words don't vanish first.
  const [accepted, setAccepted] = useState<Accepted | null>(null);
  const [isAsking, setAsking] = useState(false);
  // Counts the offers: each opens with everything chosen anew.
  const [offers, setOffers] = useState(0);
  const [isOffering, setOffering] = useState(false);

  const place = locations && newAccountsPlace(locations);
  const isBusy = folder.isBusy || setDefault.isPending;

  const refuse = (error: ApiError) => {
    setProblem(error);
    const { title, hint } = describeError(error, currentLanguage());
    announce(`${title}${i18n.language === 'en' ? '. ' : '。'}${hint}`);
  };

  const save = (to: DiskTarget) =>
    setDefault.mutate(
      { to },
      {
        onSuccess: (result) => {
          const now = newAccountsPlace(result);
          announce(
            now.id
              ? t('disks.settings.changed', { path: tildePath(now.path) })
              : t('disks.settings.changedBack'),
          );
          // 「改回預設」 leaves with the change; the focus goes to the button that stays.
          if (to.kind === 'default') changeButton.current?.focus();
          if (accountsElsewhere(result, instances ?? []).length > 0) {
            setOffers((count) => count + 1);
            setOffering(true);
          }
        },
        onError: (failure) => refuse(readError(failure)),
        onSettled: () => setAsking(false),
      },
    );

  const change = async () => {
    if (isBusy) return;
    try {
      const choice = await folder.choose();
      if (!choice) return;
      if (choice.error) {
        refuse(choice.error);
        return;
      }
      if (!choice.check) return;
      setProblem(null);
      const next = { folder: choice.folder, check: choice.check };
      if (placeWarnings(choice.check, t).length > 0) {
        setAccepted(next);
        setAsking(true);
      } else {
        save(targetOf(next));
      }
    } catch (error) {
      showError(error);
    }
  };

  return (
    <>
      <SettingsGroup title={t('disks.settings.title')} className={styles.group}>
        <SettingsRow
          className={styles.row}
          label={t('disks.settings.label')}
          labelId={labelId}
          description={
            place ? (
              <PlaceLine place={place} />
            ) : isPending ? (
              <span
                className={classNames(common.placeholder, styles.loading)}
                data-size="small"
                aria-hidden="true"
              />
            ) : undefined
          }
        >
          {place?.id !== undefined && (
            <Button
              size="small"
              aria-describedby={labelId}
              isDisabled={folder.isBusy}
              isPending={setDefault.isPending && setDefault.variables?.to.kind === 'default'}
              onPress={() => {
                if (isBusy) return;
                setProblem(null);
                save({ kind: 'default' });
              }}
            >
              {t('disks.settings.useDefault')}
            </Button>
          )}
          <Button
            ref={changeButton}
            size="small"
            icon={<FolderOpen />}
            aria-describedby={labelId}
            isPending={
              folder.isBusy || (setDefault.isPending && setDefault.variables?.to.kind !== 'default')
            }
            onPress={() => void change()}
          >
            {t('disks.settings.change')}
          </Button>
        </SettingsRow>
        <Collapse isOpen={problem !== null} className={common.revealed}>
          {problem && (
            <SettingsRow>
              <ErrorNotice
                error={problem}
                extraActions={[
                  {
                    id: 'otherFolder',
                    label: t('disks.otherFolder'),
                    onPress: () => void change(),
                  },
                ]}
              />
            </SettingsRow>
          )}
        </Collapse>
      </SettingsGroup>
      {accepted && (
        <PlaceConfirmDialog
          isOpen={isAsking}
          onOpenChange={setAsking}
          check={accepted.check}
          isPending={setDefault.isPending}
          onConfirm={() => save(targetOf(accepted))}
        />
      )}
      {offers > 0 && (
        <MoveExistingDialog key={offers} isOpen={isOffering} onOpenChange={setOffering} />
      )}
    </>
  );
}
