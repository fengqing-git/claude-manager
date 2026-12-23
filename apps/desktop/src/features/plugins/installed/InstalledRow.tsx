import {
  AppWindow,
  ArrowRight,
  Ellipsis,
  FileText,
  FolderOpen,
  Gauge,
  Power,
  PowerOff,
  RefreshCw,
  Trash,
  Users,
} from 'lucide-react';
import { useRef, useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { DevBadge } from '@/features/plugins/developer/DevBadge';
import { RemoveDevDialog } from '@/features/plugins/developer/RemoveDevDialog';
import { DevToolsSheet } from '@/features/plugins/developer/tools/DevToolsSheet';
import { opensChats } from '@/features/plugins/folders/pluginFolders';
import { DeveloperBadge } from '@/features/store/badges';
import { calmMarks } from '@/features/store/community/memberText';
import type { InstalledPlugin, InstanceView } from '@/ipc/types';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { IconButton } from '@/ui/IconButton';
import { ListRow, ListRowButton } from '@/ui/List';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { showToast } from '@/ui/Toast';
import { AccountsSheet } from './AccountsSheet';
import { FoldersSheet } from './FoldersSheet';
import styles from './InstalledRow.module.css';
import { LogsSheet } from './LogsSheet';
import { PluginIcon } from './PluginIcon';
import { PluginWhere } from './PluginWhere';
import { RowNotices } from './RowNotices';
import { UninstallDialog } from './UninstallDialog';
import { useCheckUpdates, usePluginUpdate, useSetPluginEnabled } from './usePlugins';

/** `logs-live` and `abilities`: the developer page, on its log or on what the plugin did. */
type Dialog = 'accounts' | 'folders' | 'logs' | 'logs-live' | 'abilities' | 'uninstall' | null;

export interface InstalledRowProps {
  plugin: InstalledPlugin;
  autoUpdate: boolean;
  accounts: readonly InstanceView[] | undefined;
  /** Opens the plugin's own page; without it the row has no 「開啟」. */
  onOpen?: (plugin: InstalledPlugin) => void;
  /** Shows the plugin's page in the store; the whole row answers to it. */
  onShow?: (slug: string) => void;
  /** Developer mode is on: the log follows the plugin live, and its usage shows. */
  isDevMode?: boolean;
  motion?: ListMotionRowProps;
}

/** One installed plugin: who made it, its version, where it runs, and what needs doing. */
export function InstalledRow({
  plugin,
  autoUpdate,
  accounts,
  onOpen,
  onShow,
  isDevMode = false,
  motion,
}: InstalledRowProps) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const [dialog, setDialog] = useState<Dialog>(null);
  const menu = useRef<HTMLButtonElement>(null);
  const update = usePluginUpdate(plugin);
  const setEnabled = useSetPluginEnabled((error) => showError(error));
  const check = useCheckUpdates();
  const isBlocked = plugin.blocked !== null;
  const isOff = isBlocked || !plugin.enabled;
  const canOpen = onOpen !== undefined && plugin.placements.length > 0 && !isOff;
  // Only a plugin that opens conversations reads folders, and only those picked for it.
  const hasFolders = opensChats(plugin.abilities);
  const menuLabel = t('plugins.row.menu', { name: plugin.name });
  // Loaded from a folder: not in the store, no updates, and removed rather than uninstalled.
  const dev = plugin.dev;
  const showLogs = () => setDialog(isDevMode ? 'logs-live' : 'logs');

  const enable = (enabled: boolean) => setEnabled.mutate({ plugin: plugin.id, enabled });
  const checkUpdates = () =>
    check.mutate(undefined, {
      onSuccess: (list) => {
        const found = list.plugins.find((item) => item.id === plugin.id);
        if (found && !found.update) {
          showToast({
            title: t('plugins.check.upToDate', { name: calmMarks(plugin.name) }),
            tone: 'success',
          });
        }
      },
      onError: (error) => showError(error),
    });

  const name = (
    <span className={styles.name} title={plugin.name}>
      {plugin.name}
    </span>
  );

  return (
    <ListRow className={styles.row} data-off={isOff || undefined} {...motion}>
      <PluginIcon plugin={plugin} isMuted={isOff || plugin.maintenance} className={styles.icon} />
      <div className={styles.identity}>
        <p className={styles.title}>
          {onShow && !dev ? (
            <ListRowButton
              onPress={() => onShow(plugin.slug)}
              aria-label={t('plugins.row.show', { name: plugin.name })}
              className={styles.target}
            >
              {name}
            </ListRowButton>
          ) : (
            name
          )}
          {dev ? <DevBadge /> : <DeveloperBadge tier={plugin.tier} />}
        </p>
        <p className={styles.sub}>
          {dev && (
            <>
              <span className={styles.slug}>{dev.slug}</span>
              <span className={styles.dot} aria-hidden="true" />
            </>
          )}
          {!dev && plugin.publisher && (
            <>
              <span className={styles.publisher}>{plugin.publisher}</span>
              <span className={styles.dot} aria-hidden="true" />
            </>
          )}
          <span className={styles.version}>
            {plugin.update ? (
              <>
                <span className="visually-hidden">
                  {t('plugins.version.update', {
                    current: plugin.version,
                    version: plugin.update.version,
                  })}
                </span>
                <span aria-hidden="true">{plugin.version}</span>
                <ArrowRight aria-hidden="true" />
                <span className={styles.newVersion} aria-hidden="true">
                  {plugin.update.version}
                </span>
              </>
            ) : (
              plugin.version
            )}
          </span>
          {plugin.update && !update.isUpdating && (
            <Chip variant="info" className={styles.chip}>
              {t('plugins.version.new')}
            </Chip>
          )}
        </p>
      </div>
      <PluginWhere plugin={plugin} accounts={accounts} />
      <div className={styles.actions}>
        {!isBlocked && !plugin.enabled ? (
          <Button isPending={setEnabled.isPending} onPress={() => enable(true)}>
            {t('plugins.action.enable')}
          </Button>
        ) : (
          canOpen && <Button onPress={() => onOpen(plugin)}>{t('plugins.action.open')}</Button>
        )}
        <MenuTrigger>
          <IconButton ref={menu} label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>
            {canOpen && (
              <MenuItem id="open" icon={<AppWindow />} onAction={() => onOpen(plugin)}>
                {t('plugins.action.open')}
              </MenuItem>
            )}
            {plugin.kind === 'account' && !isBlocked && (
              <MenuItem id="accounts" icon={<Users />} onAction={() => setDialog('accounts')}>
                {t('plugins.action.accounts')}
              </MenuItem>
            )}
            {hasFolders && !isBlocked && (
              <MenuItem id="folders" icon={<FolderOpen />} onAction={() => setDialog('folders')}>
                {t('plugins.action.folders')}
              </MenuItem>
            )}
            {!isBlocked && !dev && (
              <MenuItem
                id="check"
                icon={<RefreshCw />}
                isDisabled={check.isPending || update.isUpdating}
                onAction={checkUpdates}
              >
                {t('plugins.action.check')}
              </MenuItem>
            )}
            <MenuItem id="logs" icon={<FileText />} onAction={showLogs}>
              {t('plugins.action.logs')}
            </MenuItem>
            {isDevMode && (
              <MenuItem id="usage" icon={<Gauge />} onAction={() => setDialog('abilities')}>
                {t('developer.plugins.usage')}
              </MenuItem>
            )}
            {!isBlocked &&
              (plugin.enabled ? (
                <MenuItem id="disable" icon={<PowerOff />} onAction={() => enable(false)}>
                  {t('plugins.action.disable')}
                </MenuItem>
              ) : (
                <MenuItem
                  id="enable"
                  icon={<Power />}
                  isDisabled={dev !== undefined && !isDevMode}
                  onAction={() => enable(true)}
                >
                  {t('plugins.action.enable')}
                </MenuItem>
              ))}
            <MenuSeparator />
            <MenuItem
              id="uninstall"
              icon={<Trash />}
              isDestructive
              isDisabled={update.isUpdating}
              onAction={() => setDialog('uninstall')}
            >
              {dev ? t('developer.plugins.remove') : t('plugins.action.uninstall')}
            </MenuItem>
          </Menu>
        </MenuTrigger>
      </div>
      <RowNotices
        plugin={plugin}
        autoUpdate={autoUpdate}
        update={update}
        menu={menu}
        onShowLogs={showLogs}
      />

      {plugin.kind === 'account' && (
        <AccountsSheet
          plugin={plugin}
          accounts={accounts}
          isOpen={dialog === 'accounts'}
          onOpenChange={(open) => setDialog(open ? 'accounts' : null)}
        />
      )}
      {hasFolders && (
        <FoldersSheet
          plugin={plugin}
          isOpen={dialog === 'folders'}
          onOpenChange={(open) => setDialog(open ? 'folders' : null)}
        />
      )}
      <LogsSheet
        plugin={plugin}
        isOpen={dialog === 'logs'}
        onOpenChange={(open) => setDialog(open ? 'logs' : null)}
      />
      {dev ? (
        dialog === 'uninstall' && (
          <RemoveDevDialog
            plugin={plugin}
            isOpen
            onOpenChange={(open) => setDialog(open ? 'uninstall' : null)}
          />
        )
      ) : (
        <UninstallDialog
          plugin={plugin}
          isOpen={dialog === 'uninstall'}
          onOpenChange={(open) => setDialog(open ? 'uninstall' : null)}
        />
      )}
      {(dialog === 'logs-live' || dialog === 'abilities') && (
        <DevToolsSheet
          plugin={plugin}
          view={dialog === 'logs-live' ? 'logs' : 'abilities'}
          isOpen
          onOpenChange={(open) => {
            if (!open) setDialog(null);
          }}
        />
      )}
    </ListRow>
  );
}
