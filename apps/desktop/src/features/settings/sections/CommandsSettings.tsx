import { useQueryClient } from '@tanstack/react-query';
import { CircleCheck, CircleDashed, FolderOpen, TriangleAlert, Wrench } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { useDaemonMutation } from '@/ipc/mutations';
import { useInstances, useShortcuts } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { CommandStatus, ShortcutStatus } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { pathTarget } from '@/lib/pathTarget';
import { isWindows } from '@/lib/platform';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Spinner } from '@/ui/Spinner';
import { StatusDot } from '@/ui/StatusDot';
import { showToast } from '@/ui/Toast';
import styles from './CommandsSettings.module.css';
import common from './settings.module.css';

function isShadowed(command: CommandStatus): boolean {
  const kind = command.resolution?.kind;
  return kind !== undefined && kind !== 'ours' && kind !== 'notFound';
}

export function CommandsSettings() {
  const { t } = useTranslation();
  const host = useHost();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const { data: status } = useShortcuts();
  const { data: instances } = useInstances();
  const [confirmUninstall, setConfirmUninstall] = useState(false);
  const store = (next: ShortcutStatus) => queryClient.setQueryData(queryKeys.shortcuts, next);
  const install = useDaemonMutation('shortcuts.install', {
    onSuccess: (next, params) => {
      store(next);
      const target = pathTarget(next.rcFile, t);
      showToast({
        title:
          params.addToPath && next.rcFile
            ? t(
                target.userVariable
                  ? 'settings.commands.windows.addedToPath'
                  : 'settings.commands.addedToPath',
                { dir: tildePath(next.dir), file: target.name },
              )
            : t('settings.commands.installedToast'),
        tone: 'success',
      });
    },
    onError: (error) => showError(error),
  });
  // Several buttons start the same request; only the one that was pressed shows progress.
  const pendingKind = !install.isPending
    ? null
    : install.variables?.dir
      ? 'folder'
      : install.variables?.addToPath
        ? 'path'
        : 'install';
  const busy = (kind: 'install' | 'path' | 'folder') => ({
    isPending: pendingKind === kind,
    isDisabled: pendingKind !== null && pendingKind !== kind,
  });
  const uninstall = useDaemonMutation('shortcuts.uninstall', {
    onSuccess: (next) => {
      store(next);
      setConfirmUninstall(false);
      showToast({ title: t('settings.commands.uninstalled'), tone: 'success' });
    },
    onError: (error) => showError(error),
  });

  const windows = isWindows();
  if (!status) {
    return (
      <SettingsGroup>
        <SettingsRow
          label={
            <span className={styles.status}>
              <Spinner size="small" />
              {t(windows ? 'settings.commands.windows.checking' : 'settings.commands.checking')}
            </span>
          }
        />
      </SettingsGroup>
    );
  }

  const dir = tildePath(status.dir);
  const shadowed = status.commands.some(isShadowed);
  const broken = status.commands.some(
    (command) => command.link === 'broken' || command.link === 'missing',
  );
  const target = pathTarget(status.rcFile, t);
  const accountName = (command: CommandStatus) =>
    command.instance === null
      ? t('settings.commands.manager')
      : (instances?.find((view) => view.instance.id === command.instance)?.instance.name ?? '');
  const overriddenBy = (command: CommandStatus): string | null => {
    const resolution = command.resolution;
    if (!resolution || !isShadowed(command)) return null;
    switch (resolution.kind) {
      case 'alias':
        return t('settings.commands.resolution.alias', { definition: resolution.definition });
      case 'program':
        return t('settings.commands.resolution.program', { path: tildePath(resolution.path) });
      case 'function':
        return t('settings.commands.resolution.function');
      case 'builtin':
        return t('settings.commands.resolution.builtin');
      default:
        return t('settings.commands.resolution.keyword');
    }
  };

  const pathRow =
    status.dirOnPath === false ? (
      <SettingsRow
        label={
          <span className={styles.status} data-tone="warn">
            <TriangleAlert aria-hidden="true" />
            {t('settings.commands.notOnPath', { dir })}
          </span>
        }
        description={t(
          target.userVariable
            ? 'settings.commands.windows.notOnPathDescription'
            : 'settings.commands.notOnPathDescription',
          { file: target.name },
        )}
      >
        <Button size="small" {...busy('path')} onPress={() => install.mutate({ addToPath: true })}>
          {t('settings.commands.addToPath')}
        </Button>
      </SettingsRow>
    ) : status.dirOnPath === null ? (
      <SettingsRow
        label={t('settings.commands.path')}
        description={
          <span className={common.warning}>
            <TriangleAlert aria-hidden="true" />
            {t(
              windows ? 'settings.commands.windows.shellUnknown' : 'settings.commands.shellUnknown',
            )}
          </span>
        }
      />
    ) : (
      <SettingsRow label={t('settings.commands.path')}>
        <span className={common.value}>
          {status.rcFile
            ? t(
                target.userVariable
                  ? 'settings.commands.windows.pathBlock'
                  : 'settings.commands.pathBlock',
                { file: target.name },
              )
            : t('settings.commands.pathOk')}
        </span>
      </SettingsRow>
    );

  return (
    <div className={common.stack}>
      <SettingsGroup>
        {status.installed ? (
          <SettingsRow
            label={
              <span className={styles.status} data-tone="ok">
                <CircleCheck aria-hidden="true" />
                {t('settings.commands.installed', { count: status.commands.length })}
              </span>
            }
          >
            {broken && (
              <Button
                size="small"
                icon={<Wrench />}
                {...busy('install')}
                onPress={() => install.mutate({ addToPath: false })}
              >
                {t('settings.commands.repair')}
              </Button>
            )}
            <Button
              size="small"
              variant="plain"
              className={common.trailing}
              isDisabled={pendingKind !== null}
              onPress={() => setConfirmUninstall(true)}
            >
              {t('settings.commands.uninstall')}
            </Button>
          </SettingsRow>
        ) : (
          <SettingsRow
            label={
              <span className={styles.status}>
                <CircleDashed aria-hidden="true" />
                {t('settings.commands.notInstalled')}
              </span>
            }
          >
            <Button
              size="small"
              variant="primary"
              {...busy('install')}
              onPress={() => install.mutate({ addToPath: false })}
            >
              {t('settings.commands.install')}
            </Button>
          </SettingsRow>
        )}
        <SettingsRow
          label={t('settings.commands.folder')}
          description={<span className={common.mono}>{dir}</span>}
        >
          <Button
            size="small"
            icon={<FolderOpen />}
            {...busy('folder')}
            onPress={async () => {
              const picked = await host.pickFolder();
              if (picked) install.mutate({ dir: picked, addToPath: false });
            }}
          >
            {t('settings.commands.changeFolder')}
          </Button>
        </SettingsRow>
        {pathRow}
      </SettingsGroup>

      <SettingsGroup
        title={t('settings.commands.list')}
        footer={
          shadowed ? (
            <span className={common.warning}>
              <TriangleAlert aria-hidden="true" />
              {t('settings.commands.fixShadowed')}
            </span>
          ) : undefined
        }
      >
        {status.commands.map((command) => {
          const overridden = overriddenBy(command);
          const tone =
            overridden || command.link === 'conflict' || command.link === 'broken'
              ? 'warn'
              : command.link === 'installed'
                ? 'ok'
                : 'neutral';
          return (
            <SettingsRow
              key={command.name}
              label={
                <span className={styles.command}>
                  <Chip variant="command" className={styles.name}>
                    {command.name}
                  </Chip>
                  <span className={styles.account}>{accountName(command)}</span>
                  {overridden && <span className={styles.overridden}>{overridden}</span>}
                </span>
              }
            >
              <span className={styles.state} data-tone={tone}>
                <StatusDot tone={tone === 'neutral' ? 'off' : tone} size="small" />
                {overridden
                  ? t('settings.commands.overridden')
                  : t(`settings.commands.linkStates.${command.link}`)}
              </span>
            </SettingsRow>
          );
        })}
      </SettingsGroup>

      <AlertDialog
        isOpen={confirmUninstall}
        onOpenChange={setConfirmUninstall}
        tone="danger"
        title={t('settings.commands.uninstallTitle')}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              isPending={uninstall.isPending}
              onPress={() => uninstall.mutate(null)}
            >
              {t('settings.commands.uninstallConfirm')}
            </Button>
          </>
        )}
      >
        <p>
          {t(
            windows ? 'settings.commands.windows.uninstallBody' : 'settings.commands.uninstallBody',
            { dir, file: target.name },
          )}
        </p>
      </AlertDialog>
    </div>
  );
}
