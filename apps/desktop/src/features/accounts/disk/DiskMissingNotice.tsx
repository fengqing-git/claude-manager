import { CircleAlert, FolderSearch, RefreshCw, Settings, Unplug } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import notice from '@/features/workspace/WorkspaceNotice.module.css';
import { currentLanguage } from '@/i18n';
import { describeDiskMissing } from '@/i18n/diskText';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { useDiskLocationMutation } from '@/ipc/mutations';
import type { ApiError, DiskMissing, InstanceView } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { Disclosure } from '@/ui/Disclosure';
import { InlineError } from '@/ui/InlineError';
import { showToast } from '@/ui/Toast';
import { missingDisk } from '../accountStatus';
import styles from './DiskMissingNotice.module.css';
import { useRelocateDisks } from './useRelocateDisks';

export interface DiskMissingNoticeProps {
  view: InstanceView;
  /** A block among the notices of the account's row, or the strip under the workspace's toolbar. */
  shape: 'row' | 'strip';
}

/**
 * Why a stopped account's sandbox can't be reached, and what brings it back. The daemon keeps
 * looking, so it waits calmly and goes away by itself.
 */
export function DiskMissingNotice({ view, shape }: DiskMissingNoticeProps) {
  const missing = missingDisk(view.status);
  return missing ? <Notice view={view} missing={missing} shape={shape} /> : null;
}

function Notice({ view, missing, shape }: DiskMissingNoticeProps & { missing: DiskMissing }) {
  const { t } = useTranslation();
  const relocate = useRelocateDisks(view);
  const stop = currentLanguage() === 'en' ? '. ' : '。';
  const { osError } = missing;
  const text = describeDiskMissing(missing.cause, missing.path, t);
  const actions = <Actions view={view} missing={missing} relocate={relocate} />;
  const refusal = relocate.error && (
    <span className={styles.refusal} role="alert">
      <CircleAlert aria-hidden="true" />
      <span>{refusalText(relocate.error, stop)}</span>
    </span>
  );

  if (shape === 'row') {
    return (
      <div role="status">
        <InlineError
          className={styles.row}
          tone="warn"
          icon={<Unplug />}
          title={text.title}
          hint={
            <>
              {text.hint}
              {refusal}
            </>
          }
          details={osError && { code: osError.code, message: osError.message }}
          actions={actions}
        />
      </div>
    );
  }
  return (
    <div className={classNames(notice.notice, styles.strip)} data-tone="warn" role="status">
      <span className={classNames(notice.icon, styles.icon)} aria-hidden="true">
        <Unplug />
      </span>
      <div className={classNames(notice.message, styles.message)}>
        <p>
          <strong>
            {text.title}
            {stop}
          </strong>
          {text.hint}
        </p>
        {refusal}
        {osError && (
          <Disclosure title={t('common.details')} className={styles.details} level={2}>
            <p className="mono selectable">{`${osError.code} · ${osError.message}`}</p>
          </Disclosure>
        )}
      </div>
      <div className={classNames(notice.actions, styles.actions)}>{actions}</div>
    </div>
  );
}

function Actions({
  view,
  missing,
  relocate,
}: {
  view: InstanceView;
  missing: DiskMissing;
  relocate: ReturnType<typeof useRelocateDisks>;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const isLinked = useLinkedWindow() !== null;
  const { id } = view.instance;
  const isRefused = missing.cause === 'refused';
  const recheck = useDiskLocationMutation('diskLocation.recheck', {
    onSuccess: (places) => {
      const still = [places.default, ...places.locations].find(
        (place) => place.missing && place.accounts.some(({ instance }) => instance === id),
      );
      if (still) showToast({ title: t('disks.missing.still', { path: tildePath(still.path) }) });
    },
    onError: (error) => showError(error, { instanceId: id }),
  });
  return (
    <>
      <Button
        size="small"
        icon={<RefreshCw />}
        isPending={recheck.isPending}
        onPress={() => recheck.mutate(null)}
      >
        {t('disks.missing.recheck')}
      </Button>
      {/* What macOS refuses is where it was: only the permission brings it back. */}
      {relocate.canLocate && !isRefused && (
        <Button
          size="small"
          icon={<FolderSearch />}
          isPending={relocate.isPending}
          onPress={relocate.locate}
        >
          {t('disks.missing.locate')}
        </Button>
      )}
      {isRefused && !isLinked && (
        <Button
          size="small"
          icon={<Settings />}
          onPress={() => void host.openSystemSettings('filesAndFolders')}
        >
          {t('disks.missing.openSettings')}
        </Button>
      )}
    </>
  );
}

/** The reason alone where it says it all: that the folder can't be used shows from the button. */
function refusalText(error: ApiError, stop: string): string {
  const { title, hint } = describeError(error, currentLanguage());
  return error.code === 'disk_location_unusable' ? hint : `${title}${stop}${hint}`;
}
