import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { Archive, Folder, Route, SlidersHorizontal, Users } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { isReadOnlyForAll } from '@/features/folders/access';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, BackupSummary, RestoreReport } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { baseName, tildePath } from '@/lib/paths';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SecureField } from '@/ui/SecureField';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { showToast } from '@/ui/Toast';
import styles from './BackupSheets.module.css';

/** Shared folders that can't be used as restored: they need the person's attention. */
function foldersNeedingAttention(report: RestoreReport): number {
  return report.folders.filter((folder) => folder.state !== 'ok').length;
}

function PreviewLine({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <span className={styles.previewLine}>
      <span className={styles.previewIcon} aria-hidden="true">
        {icon}
      </span>
      <span>{children}</span>
    </span>
  );
}

/** Pick a backup, unlock it, look at what it holds, then restore. */
export function RestoreBackupSheet(props: ModalProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const host = useHost();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [path, setPath] = useState<string | null>(null);
  const [password, setPassword] = useState('');
  const [summary, setSummary] = useState<BackupSummary | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const inspect = useDaemonMutation('backup.inspect', {
    onSuccess: setSummary,
    onError: (failure) => setError(toApiError(failure)),
  });
  const restore = useDaemonMutation('backup.restore', {
    onSuccess: async (report) => {
      props.onOpenChange(false);
      const attention = foldersNeedingAttention(report);
      // Older backups can leave a folder read-only for every account it is shared with.
      const folders = await queryClient
        .fetchQuery({
          queryKey: queryKeys.folders,
          queryFn: () => client.call('folder.list', null),
          staleTime: 0,
        })
        .catch(() => []);
      const locked = folders.filter(isReadOnlyForAll).length;
      showToast({
        title: t('settings.backup.restored'),
        description:
          attention > 0
            ? t('settings.backup.restoredFoldersNeedAttention', { count: attention })
            : locked > 0
              ? t('settings.backup.restoredFoldersReadOnly', { count: locked })
              : t('settings.backup.restoredSummary', {
                  accounts: report.accounts.length,
                  proxies: report.proxies.length,
                  folders: report.folders.length,
                }),
        tone: 'success',
        action:
          attention + locked > 0
            ? {
                label: t('settings.backup.viewFolders'),
                onAction: () => void navigate({ to: '/folders' }),
              }
            : undefined,
      });
    },
    onError: (failure) => setError(toApiError(failure)),
  });

  const choose = async () => {
    try {
      const picked = await host.pickBackupFile();
      if (picked) {
        setPath(picked);
        setSummary(null);
        setError(null);
      }
    } catch (failure) {
      setError(toApiError(failure));
    }
  };
  const runRestore = () => {
    setError(null);
    if (path) restore.mutate({ path, password });
  };
  // Shown under the password field while it is there; after the preview, like any error.
  const wrongPassword = error?.code === 'backup_wrong_password' && !summary;
  const created = summary ? format.dateTime(summary.createdAt) : null;

  return (
    <Sheet
      {...props}
      title={t('settings.backup.restoreTitle')}
      isDismissable={!path}
      footer={(close) => (
        <>
          <Button onPress={close}>{t('common.cancel')}</Button>
          {summary ? (
            <Button variant="primary" isPending={restore.isPending} onPress={runRestore}>
              {t('settings.backup.restoreConfirm')}
            </Button>
          ) : (
            <Button
              variant="primary"
              isDisabled={!path || password.length === 0}
              isPending={inspect.isPending}
              onPress={() => {
                setError(null);
                if (path) inspect.mutate({ path, password });
              }}
            >
              {t('settings.backup.next')}
            </Button>
          )}
        </>
      )}
    >
      <div className={styles.form}>
        <div className={styles.file}>
          <span className={styles.fileIcon} aria-hidden="true">
            <Archive />
          </span>
          <div className={styles.fileText}>
            {path ? (
              <>
                <span className={styles.fileName}>{baseName(path)}</span>
                <span className={styles.filePath}>{tildePath(path)}</span>
              </>
            ) : (
              <span className={styles.noFile}>{t('settings.backup.noFile')}</span>
            )}
          </div>
          <Button size="small" onPress={() => void choose()}>
            {path ? t('settings.backup.changeFile') : t('settings.backup.chooseFile')}
          </Button>
        </div>
        <Collapse isOpen={Boolean(path && !summary)} gap="16px">
          {path && (
            <form
              onSubmit={(event) => {
                event.preventDefault();
                if (password) inspect.mutate({ path, password });
              }}
            >
              <SecureField
                label={t('settings.backup.password')}
                value={password}
                onChange={(value) => {
                  setPassword(value);
                  setError(null);
                }}
                autoFocus
                errorMessage={
                  wrongPassword && error ? describeError(error, currentLanguage()).title : undefined
                }
              />
              <button type="submit" hidden />
            </form>
          )}
        </Collapse>
        <Collapse isOpen={summary !== null} gap="16px">
          {summary && (
            <SettingsGroup
              title={t('settings.backup.preview')}
              footer={
                <>
                  {created && (
                    <span className={styles.footLine}>
                      {t('settings.backup.createdAt', {
                        date: created,
                        version: summary.appVersion,
                      })}
                    </span>
                  )}
                  <span className={styles.footLine}>{t('settings.backup.mergeNote')}</span>
                </>
              }
            >
              <SettingsRow
                label={
                  <PreviewLine icon={<Users />}>
                    {t('settings.backup.previewAccounts', {
                      count: summary.accounts.length,
                      names: format.list(summary.accounts.map((account) => account.name)),
                    })}
                  </PreviewLine>
                }
              />
              <SettingsRow
                label={
                  <PreviewLine icon={<Route />}>
                    {summary.hasCredentials
                      ? t('settings.backup.previewProxiesWithCredentials', {
                          count: summary.proxies,
                        })
                      : t('settings.backup.previewProxies', { count: summary.proxies })}
                  </PreviewLine>
                }
              />
              <SettingsRow
                label={
                  <PreviewLine icon={<Folder />}>
                    {t('settings.backup.previewFolders', { count: summary.folders })}
                  </PreviewLine>
                }
              />
              <SettingsRow
                label={
                  <PreviewLine icon={<SlidersHorizontal />}>
                    {t('settings.backup.previewPreferences')}
                  </PreviewLine>
                }
              />
            </SettingsGroup>
          )}
        </Collapse>
        <Collapse isOpen={Boolean(error && !wrongPassword)} gap="16px">
          {error && (
            <ErrorNotice
              error={error}
              title={error.code === 'busy' ? t('settings.backup.restoreBusy') : undefined}
              retry={summary ? runRestore : undefined}
            />
          )}
        </Collapse>
      </div>
    </Sheet>
  );
}
