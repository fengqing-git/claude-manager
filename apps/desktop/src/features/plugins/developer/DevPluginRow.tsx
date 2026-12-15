import {
  AppWindow,
  CircleAlert,
  Ellipsis,
  FileText,
  FolderCode,
  FolderOpen,
  Gauge,
  Power,
  PowerOff,
  RotateCw,
  Trash,
} from 'lucide-react';
import { useId } from 'react';
import { Button as AriaButton, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { usePluginOpener } from '@/features/plugins/frame/openPlugin';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import { useSetPluginEnabled } from '@/features/plugins/installed/usePlugins';
import { calmMarks } from '@/features/store/community/memberText';
import { useHost } from '@/ipc/DaemonProvider';
import type { DevPlugin, InstalledPlugin } from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { SettingsRow } from '@/ui/SettingsGroup';
import { StatusDot, type StatusTone } from '@/ui/StatusDot';
import { Switch } from '@/ui/Switch';
import { showToast } from '@/ui/Toast';
import { BuildFailure } from './BuildFailure';
import { BuildProgress } from './BuildProgress';
import styles from './DevPluginRow.module.css';
import type { DevToolsView } from './tools/DevToolsSheet';
import { useDevAutoReload, useDevCancel, useDevInstall, useDevReload } from './useDevActions';
import { WaitingNotice } from './WaitingNotice';

type RowState = 'running' | 'starting' | 'stopped' | 'failed' | 'off';

const TONES: Record<RowState, StatusTone> = {
  running: 'ok',
  starting: 'warn',
  stopped: 'off',
  failed: 'danger',
  off: 'off',
};

/** Unknown until `plugin.list` is in, so the row doesn't look stopped while it loads. */
function rowState(plugin: InstalledPlugin | undefined): RowState | null {
  if (!plugin) return null;
  if (!plugin.enabled) return 'off';
  return plugin.state;
}

export interface DevPluginRowProps {
  dev: DevPlugin;
  /** The same plugin in `plugin.list`, for its switch, state and pages. */
  installed: InstalledPlugin | undefined;
  isDevMode: boolean;
  motion?: ListMotionRowProps;
  onTools: (view: DevToolsView) => void;
  onRemove: () => void;
}

/**
 * A plugin loaded from a folder: its slug as its manifest has it, the folder, the version that
 * runs and which build of the folder it is, and whether it runs. A rebuild under way, one that
 * failed (the version before goes on running) and one waiting to be allowed show under it.
 */
export function DevPluginRow({
  dev,
  installed,
  isDevMode,
  motion,
  onTools,
  onRemove,
}: DevPluginRowProps) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const detailId = useId();
  const reload = useDevReload();
  const autoReload = useDevAutoReload(showError);
  const setEnabled = useSetPluginEnabled(showError);
  const install = useDevInstall();
  const cancel = useDevCancel();
  const open = usePluginOpener(installed);
  const state = rowState(installed);
  const isMuted = state !== null && state !== 'running';
  const last = dev.lastBuild;
  const isBuilding = last?.state === 'running' || reload.isPending;
  const menuLabel = t('plugins.row.menu', { name: dev.name });
  const revealLabel = t(isWindows() ? 'common.windows.showInFinder' : 'common.showInFinder');

  const reveal = () => void host.revealInFinder(dev.folder).catch(showError);
  const rebuild = () =>
    reload.mutate(dev.id, {
      onSuccess: (result) => {
        // A failed build says so in the row, and one that does more asks there first.
        if (result.build.state === 'succeeded' && !result.preview) {
          showToast({
            title: t('developer.plugins.reloaded', { name: calmMarks(dev.name) }),
            tone: 'success',
          });
        }
      },
      onError: (error) => showError(error),
    });
  const enable = (enabled: boolean) => setEnabled.mutate({ plugin: dev.id, enabled });
  const allow = (packageId: string) =>
    install.mutate({ package: packageId, accounts: [] }, { onError: (error) => showError(error) });

  return (
    <SettingsRow as="li" className={styles.row} {...motion} data-off={isMuted || undefined}>
      <div className={styles.layout}>
        {installed ? (
          <PluginIcon plugin={installed} isMuted={isMuted} className={styles.icon} />
        ) : (
          <span className={styles.icon} />
        )}
        <div className={styles.identity}>
          <p className={styles.name} title={dev.name}>
            {dev.name}
          </p>
          <p id={detailId} className={styles.detail}>
            <span className={styles.slug}>{dev.slug}</span>
            <span aria-hidden="true">·</span>
            <span className={styles.version}>
              {t('developer.plugins.version', { version: dev.version, build: dev.build })}
            </span>
            {state && (
              <>
                <span aria-hidden="true">·</span>
                <span className={styles.state} data-tone={TONES[state]}>
                  <StatusDot tone={TONES[state]} size="small" />
                  {t(`developer.plugins.state.${state}`)}
                </span>
              </>
            )}
          </p>
        </div>
        <div className={styles.actions}>
          <Button
            size="small"
            icon={<RotateCw />}
            isDisabled={!isDevMode || isBuilding}
            isPending={reload.isPending}
            aria-describedby={detailId}
            onPress={rebuild}
          >
            {t('developer.plugins.reload')}
          </Button>
          <MenuTrigger>
            <IconButton size="small" label={menuLabel} icon={<Ellipsis />} />
            <Menu aria-label={menuLabel}>
              {open && (
                <MenuItem id="open" icon={<AppWindow />} onAction={open}>
                  {t('plugins.action.open')}
                </MenuItem>
              )}
              <MenuItem
                id="logs"
                icon={<FileText />}
                isDisabled={!isDevMode}
                onAction={() => onTools('logs')}
              >
                {t('developer.plugins.logs')}
              </MenuItem>
              <MenuItem
                id="usage"
                icon={<Gauge />}
                isDisabled={!isDevMode}
                onAction={() => onTools('abilities')}
              >
                {t('developer.plugins.usage')}
              </MenuItem>
              <MenuItem id="reveal" icon={<FolderOpen />} onAction={reveal}>
                {revealLabel}
              </MenuItem>
              <MenuSeparator />
              {installed?.enabled ? (
                <MenuItem id="disable" icon={<PowerOff />} onAction={() => enable(false)}>
                  {t('plugins.action.disable')}
                </MenuItem>
              ) : (
                <MenuItem
                  id="enable"
                  icon={<Power />}
                  isDisabled={!isDevMode || !installed}
                  onAction={() => enable(true)}
                >
                  {t('plugins.action.enable')}
                </MenuItem>
              )}
              <MenuSeparator />
              <MenuItem id="remove" icon={<Trash />} isDestructive onAction={onRemove}>
                {t('developer.plugins.remove')}
              </MenuItem>
            </Menu>
          </MenuTrigger>
        </div>
        <div className={styles.footer}>
          <AriaButton
            className={styles.folder}
            aria-label={`${revealLabel}: ${tildePath(dev.folder)}`}
            onPress={reveal}
          >
            <FolderCode aria-hidden="true" />
            <span className={styles.folderPath} title={dev.folder}>
              {tildePath(dev.folder)}
            </span>
          </AriaButton>
          <Switch
            className={styles.autoReload}
            isSelected={dev.autoReload}
            isDisabled={!isDevMode}
            onChange={(enabled) => autoReload.mutate({ plugin: dev.id, enabled })}
          >
            {t('developer.plugins.autoReload')}
          </Switch>
        </div>
        {(last || dev.waiting || state === 'failed') && (
          <div className={styles.notices}>
            {last?.state === 'running' && (
              <div className={styles.building}>
                <BuildProgress
                  build={last}
                  isCancelling={cancel.isPending}
                  onCancel={() =>
                    cancel.mutate(undefined, { onError: (error) => showError(error) })
                  }
                />
              </div>
            )}
            {last?.state === 'failed' && (
              <BuildFailure
                build={last}
                lead={t('developer.failure.reload')}
                isRetrying={reload.isPending}
                onRetry={isDevMode ? rebuild : undefined}
              />
            )}
            {dev.waiting && (
              <WaitingNotice
                waiting={dev.waiting}
                isInstalling={install.isPending}
                onAllow={() => allow(dev.waiting?.plugin.package ?? '')}
              />
            )}
            {state === 'failed' && (
              <p className={styles.crashed} role="status">
                <CircleAlert aria-hidden="true" />
                <span>{t('plugins.failed')}</span>
                <Button size="small" variant="plain" onPress={() => onTools('logs')}>
                  {t('developer.plugins.logs')}
                </Button>
              </p>
            )}
          </div>
        )}
      </div>
    </SettingsRow>
  );
}
