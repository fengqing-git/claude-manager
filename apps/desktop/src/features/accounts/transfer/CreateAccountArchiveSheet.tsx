import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError, ArchiveStage, InstanceId } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { SecureField } from '@/ui/SecureField';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import { isCopyRestrictedError, isExportRestricted } from '../copyRestriction';
import styles from './AccountArchiveSheets.module.css';
import { ArchiveProgress } from './ArchiveProgress';
import { archiveFileName } from './archiveFileName';
import { CopyRestrictedNotice } from './CopyRestrictedNotice';
import { FrontPasswordsNote } from './FrontPasswordsNote';
import { useArchiveProgress } from './useArchiveProgress';

const MIN_PASSWORD = 12;
/** Until the daemon names the stages this account needs. */
const EXPORT_STAGES: ArchiveStage[] = ['preparing', 'writing', 'verifying'];
/** Every stage an export can name (the daemon's `export_stages`, after preparing). */
const EVERY_EXPORT_STAGE: ArchiveStage[] = [
  'preparing',
  'linuxCopy',
  'linuxCheck',
  'scanning',
  'writing',
  'verifying',
];

interface Props extends ModalProps {
  instanceId: InstanceId;
}

interface Destination {
  path: string;
  replaces: boolean;
}

/** The sandbox disk has errors that only starting the account can repair. */
function isLinuxDiskDamaged(error: ApiError | null): error is ApiError {
  return (
    error?.code === 'account_archive_unsupported' && error.params?.reason === 'linux_disk_damaged'
  );
}

/**
 * Packs one stopped account into a password-protected file for another computer. A company seat
 * this person may not copy, known before or found while packing, and a damaged sandbox disk end
 * in the reason and a way to close, never in a retry that would fail the same way.
 */
export function CreateAccountArchiveSheet({ instanceId, ...props }: Props) {
  const { t } = useTranslation();
  const host = useHost();
  const view = useInstanceById(instanceId);
  const [password, setPassword] = useState('');
  const [again, setAgain] = useState('');
  const [submitted, setSubmitted] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [destination, setDestination] = useState<Destination | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const progress = useArchiveProgress(EXPORT_STAGES);
  const create = useDaemonMutation('account.archive.create', {
    onSuccess: ({ path }) => {
      progress.end();
      setPassword('');
      setAgain('');
      props.onOpenChange(false);
      showToast({ title: t('accountTransfer.saved', { file: baseName(path) }), tone: 'success' });
    },
    onError: (failure) => {
      const cancelled = progress.end();
      const reason = toApiError(failure);
      if (reason.code === 'cancelled' && cancelled) {
        showToast({ title: t('accountTransfer.exportCancelled') });
        return;
      }
      if (isCopyRestrictedError(reason) || isLinuxDiskDamaged(reason)) {
        setPassword('');
        setAgain('');
      }
      setError(reason);
    },
  });
  const tooShort = [...password].length < MIN_PASSWORD;
  const tooLong = new TextEncoder().encode(password).length > 1024;
  const running = create.isPending;
  const pending = running || choosing;
  const restricted =
    !running &&
    ((view !== undefined && isExportRestricted(view.status)) || isCopyRestrictedError(error));
  const damaged = !running && !restricted && isLinuxDiskDamaged(error);
  const start = (chosen: Destination) => {
    setError(null);
    setDestination(chosen);
    create.mutate({
      instanceId,
      path: chosen.path,
      password,
      overwrite: chosen.replaces,
      // Chrome's data is on the sandbox's disk; there is no other browser profile to leave out.
      withoutBrowser: false,
      operation: progress.begin(),
    });
  };
  const save = async () => {
    if (pending) return;
    setSubmitted(true);
    setError(null);
    if (tooShort || tooLong || password !== again) return;
    setChoosing(true);
    try {
      const chosen = await host.chooseAccountArchiveDestination(
        archiveFileName(view?.instance.name ?? ''),
      );
      if (chosen) start(chosen);
    } catch (failure) {
      setError(toApiError(failure));
    } finally {
      setChoosing(false);
    }
  };
  return (
    <Sheet
      {...props}
      title={
        view
          ? t('accountTransfer.exportSheetTitle', { name: view.instance.name })
          : t('accountTransfer.exportTitle')
      }
      size="small"
      isDismissable={!pending && (password.length === 0 || restricted)}
      isClosable={!running}
      onOpenChange={(open) => {
        if (!pending) props.onOpenChange(open);
      }}
      footer={(close) =>
        running ? (
          <Button isPending={progress.cancelling} onPress={() => void progress.cancel()}>
            {t(progress.cancelling ? 'accountTransfer.cancelling' : 'accountTransfer.cancelExport')}
          </Button>
        ) : restricted || damaged ? (
          <Button key="close" variant="primary" autoFocus isDisabled={choosing} onPress={close}>
            {t('common.close')}
          </Button>
        ) : (
          <>
            <Button isDisabled={pending} onPress={close}>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" isPending={pending} onPress={() => void save()}>
              {t('accountTransfer.export')}
            </Button>
          </>
        )
      }
    >
      {running && progress.view && destination ? (
        <ArchiveProgress
          kind="export"
          file={baseName(destination.path)}
          progress={progress.view}
          room={EVERY_EXPORT_STAGE.length}
        />
      ) : restricted ? (
        <CopyRestrictedNotice />
      ) : damaged ? (
        <ErrorNotice error={error} />
      ) : (
        <form
          className={styles.form}
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <div className={styles.fields}>
            <SecureField
              autoFocus
              label={t('accountTransfer.password')}
              value={password}
              onChange={setPassword}
              isDisabled={pending}
              description={t('accountTransfer.passwordHint', { min: MIN_PASSWORD })}
              errorMessage={
                submitted && (tooShort || tooLong)
                  ? t(
                      tooShort
                        ? 'accountTransfer.passwordTooShort'
                        : 'accountTransfer.passwordTooLong',
                      { min: MIN_PASSWORD },
                    )
                  : undefined
              }
            />
            <SecureField
              label={t('accountTransfer.confirmPassword')}
              value={again}
              onChange={setAgain}
              isDisabled={pending}
              errorMessage={
                submitted && password !== again ? t('accountTransfer.passwordMismatch') : undefined
              }
            />
          </div>
          <dl className={styles.facts}>
            <dt>{t('accountTransfer.includes')}</dt>
            <dd>{t('accountTransfer.includesList')}</dd>
            <dt>{t('accountTransfer.excludes')}</dt>
            <dd>
              {t(
                isWindows()
                  ? 'accountTransfer.windows.excludesList'
                  : 'accountTransfer.excludesList',
              )}
            </dd>
          </dl>
          <FrontPasswordsNote proxyId={view?.instance.proxyId} />
          <p className={styles.note}>{t('accountTransfer.sourcePreserved')}</p>
          <p className={styles.note}>{t('accountTransfer.browserNote')}</p>
          <p className={styles.note}>
            {t(
              isWindows()
                ? 'accountTransfer.windows.compatibility'
                : 'accountTransfer.compatibility',
            )}
          </p>
          {error && <ErrorNotice error={error} />}
          <button type="submit" hidden />
        </form>
      )}
    </Sheet>
  );
}
