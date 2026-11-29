import { Ellipsis, History, Pencil, RefreshCw, Trash2 } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useSetMcpEnabled } from '@/ipc/mutations';
import type { InstanceView, McpServer } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { IconButton } from '@/ui/IconButton';
import { InlineError } from '@/ui/InlineError';
import { ListRow, ListRowButton } from '@/ui/List';
import { Menu, MenuItem } from '@/ui/Menu';
import { Switch } from '@/ui/Switch';
import styles from './McpServerRow.module.css';
import { isEnabledFor } from './mcpServer';
import { ServerIcon } from './ServerIcon';
import { useServerView } from './useServerView';

export interface McpServerRowProps {
  server: McpServer;
  accounts: InstanceView[];
  onOpen: (server: McpServer) => void;
  onRemove: (server: McpServer) => void;
  /** Reads the servers again, after the person fixed one in Claude Code. */
  onRecheck: () => void;
  isRechecking: boolean;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

const SHOWN_AVATARS = 4;

/** Who may use a server of this computer, as faces; said in words for screen readers. */
function AccessFaces({ enabled }: { enabled: readonly InstanceView[] }) {
  const { t } = useTranslation();
  const format = useFormat();
  if (enabled.length === 0) return <p className={styles.none}>{t('mcp.noAccess')}</p>;
  const shown = enabled.slice(0, SHOWN_AVATARS);
  return (
    <>
      <p className="visually-hidden">
        {t('mcp.accessSummary', {
          accounts: format.list(enabled.map((entry) => entry.instance.name)),
        })}
      </p>
      <p className={styles.avatars} aria-hidden="true">
        {shown.map(({ instance }) => (
          <AccountAvatar key={instance.id} instance={instance} />
        ))}
        {enabled.length > shown.length && (
          <span className={styles.more}>+{enabled.length - shown.length}</span>
        )}
      </p>
    </>
  );
}

/** A Linux server concerns only its own account: its switch sits right on the row. */
function OwnerSwitch({
  server,
  owner,
  label,
}: {
  server: McpServer;
  owner: InstanceView;
  label: string;
}) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const setEnabled = useSetMcpEnabled({ onError: (error) => showError(error) });
  return (
    <Switch
      aria-label={t('mcp.vm.rowToggle', { account: owner.instance.name, server: label })}
      isSelected={isEnabledFor(server, owner.instance.id)}
      isDisabled={owner.status.state.kind !== 'running'}
      onChange={(enabled) =>
        setEnabled.mutate({ server: server.id, instance: owner.instance.id, enabled })
      }
    />
  );
}

/**
 * One server: its name, one short line on where it is set up, and one slot at the end that lines
 * up down the list: who may use it, or, for an account's own server, its switch.
 */
export function McpServerRow({
  server,
  accounts,
  onOpen,
  onRemove,
  onRecheck,
  isRechecking,
  motion,
}: McpServerRowProps) {
  const { t } = useTranslation();
  const view = useServerView(server, accounts);
  const { triggerProps, state: menuState } = useContextMenu();
  const menuLabel = t('mcp.more', { name: view.name });

  const items = (
    <>
      <MenuItem id="edit" icon={<Pencil />} onAction={() => onOpen(server)}>
        {t('mcp.edit')}
      </MenuItem>
      {view.isRemovable && (
        <MenuItem
          id="remove"
          icon={<Trash2 />}
          // A destructive item keeps its red even when disabled, so only an available one is.
          isDestructive={view.ownerRunning}
          isDisabled={!view.ownerRunning}
          onAction={() => onRemove(server)}
        >
          {t('mcp.removeMenu')}
        </MenuItem>
      )}
    </>
  );

  return (
    <ListRow
      className={styles.row}
      data-problem={view.hasProblem ? true : undefined}
      {...triggerProps}
      {...motion}
    >
      <span className={styles.icon} aria-hidden="true">
        <ServerIcon server={server} />
      </span>
      <div className={styles.identity}>
        <p className={styles.title}>
          <ListRowButton onPress={() => onOpen(server)} className={styles.name}>
            {view.name}
          </ListRowButton>
          {view.hasProblem && <Chip variant="warn">{t('mcp.unavailable')}</Chip>}
          {view.isStale && <Chip>{t('mcp.vm.stale.label')}</Chip>}
          {/* A Linux server's section already says where it runs. */}
          {!view.vm && <span className={styles.kind}>{view.route}</span>}
        </p>
        <p className={styles.source} title={view.project ?? undefined}>
          {view.brief}
        </p>
        {view.isStale && (
          <p className={styles.stale}>
            <History aria-hidden="true" />
            {t('mcp.vm.stale.short')}
          </p>
        )}
      </div>
      <div className={styles.access}>
        {view.owner ? (
          <OwnerSwitch server={server} owner={view.owner} label={view.name} />
        ) : (
          <AccessFaces enabled={view.enabled} />
        )}
      </div>
      <div className={styles.actions}>
        <MenuTrigger>
          <IconButton label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>{items}</Menu>
        </MenuTrigger>
      </div>
      <Collapse isOpen={view.hasProblem} className={styles.notice}>
        <InlineError
          tone="warn"
          title={t('mcp.problem.title')}
          hint={view.problemHint}
          actions={
            view.vm ? undefined : view.isRemovable ? (
              <Button size="small" onPress={() => onRemove(server)}>
                {t('mcp.removeMenu')}
              </Button>
            ) : (
              <Button
                size="small"
                icon={<RefreshCw />}
                isPending={isRechecking}
                onPress={onRecheck}
              >
                {t('mcp.recheck')}
              </Button>
            )
          }
        />
      </Collapse>
      <ContextMenu state={menuState} aria-label={server.name}>
        {items}
      </ContextMenu>
    </ListRow>
  );
}
