import { Copy, Ellipsis, Pencil, RefreshCw, SquareTerminal, Trash } from 'lucide-react';
import { useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useHost } from '@/ipc/DaemonProvider';
import type { InstanceView, SshServer, SshServerActivity } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import type { ListMotionRowProps } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { ContextMenu, useContextMenu } from '@/ui/ContextMenu';
import { IconButton } from '@/ui/IconButton';
import { ListRow, ListRowButton } from '@/ui/List';
import { Menu, MenuItem, MenuSeparator } from '@/ui/Menu';
import { StatusDot } from '@/ui/StatusDot';
import { showToast } from '@/ui/Toast';
import { HostKeyCard } from './HostKeyCard';
import { SshAccessFaces } from './SshAccessFaces';
import { hasActivity, SshActivityLine } from './SshActivityLine';
import styles from './SshServerRow.module.css';
import { SshTestOutcome } from './SshTestOutcome';
import { pendingHostKey, STATE_TONES, serverState, sshAddress, sshCommand } from './sshServer';
import {
  isHostKeyError,
  useAcceptedHostKey,
  useIsTestingSsh,
  useSshTestResult,
  useSshTests,
} from './useSshTests';

export interface SshServerRowProps {
  server: SshServer;
  /** The jump server's or proxy's name, when it does not connect directly. */
  via: string | null;
  /** The accounts whose Claude may use it, in account order. */
  accounts: InstanceView[];
  allAccounts: readonly InstanceView[];
  activity: SshServerActivity | undefined;
  onOpenTerminal: (server: SshServer) => void;
  onDelete: (server: SshServer) => void;
  /** From the list's `useListMotion`. */
  motion?: ListMotionRowProps;
}

/**
 * One server: whether it is in use or still waits for its host key, where it is, what it is
 * for, and who may use it. The row opens its editor; a test that meets an unknown host key asks
 * about it right under the row.
 */
export function SshServerRow({
  server,
  via,
  accounts,
  allAccounts,
  activity,
  onOpenTerminal,
  onDelete,
  motion,
}: SshServerRowProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const host = useHost();
  const tests = useSshTests();
  const result = useSshTestResult(server);
  const isTesting = useIsTestingSsh(server.id);
  const accepted = useAcceptedHostKey(server.id);
  const { triggerProps, state: menuState } = useContextMenu();
  // The terminal waits for the host key question when the server was never recognized.
  const [terminalAfterTrust, setTerminalAfterTrust] = useState(false);
  const [isTrusting, setTrusting] = useState(false);

  const state = serverState(server, activity, result);
  const statusText = isTesting ? t('sshServers.result.testing') : t(`sshServers.state.${state}`);
  const pending = isTesting ? null : pendingHostKey(result, accepted);
  const edit = () => dialogs.open({ kind: 'sshServerEditor', serverId: server.id });
  const menuLabel = t('sshServers.more', { name: server.name });
  const command = sshCommand(server);

  const openTerminal = () => {
    if (server.hostKey) {
      onOpenTerminal(server);
      return;
    }
    setTerminalAfterTrust(true);
    void tests.test(server).then((answer) => {
      if (answer.isOk) {
        setTerminalAfterTrust(false);
        onOpenTerminal(server);
      }
    });
  };

  const trust = async () => {
    if (!pending) return;
    setTrusting(true);
    const answer = await tests.trust(server, pending.key);
    setTrusting(false);
    if (
      terminalAfterTrust &&
      answer.hostKey?.key === pending.key &&
      !isHostKeyError(answer.error)
    ) {
      setTerminalAfterTrust(false);
      if (answer.isOk) onOpenTerminal(server);
    }
  };

  const items = (
    <>
      <MenuItem id="edit" icon={<Pencil />} onAction={edit}>
        {t('sshServers.edit')}
      </MenuItem>
      <MenuItem
        id="copy"
        icon={<Copy />}
        onAction={() =>
          void host
            .copyText(command)
            .then(() =>
              showToast({ title: t('sshServers.commandCopied', { command }), tone: 'success' }),
            )
        }
      >
        {t('sshServers.copyCommand')}
      </MenuItem>
      <MenuSeparator />
      <MenuItem id="delete" icon={<Trash />} isDestructive onAction={() => onDelete(server)}>
        {t('sshServers.delete')}
      </MenuItem>
    </>
  );

  const showsActivity = hasActivity(activity);
  const showsOutcome = !isTesting && !pending && result !== undefined;

  return (
    <ListRow className={styles.row} data-state={state} {...triggerProps} {...motion}>
      <div className={styles.identity}>
        <StatusDot tone={STATE_TONES[state]} className={styles.dot} />
        <p className={styles.title}>
          <ListRowButton
            onPress={edit}
            aria-label={t('sshServers.rowLabel', { name: server.name, status: statusText })}
            className={styles.name}
          >
            {server.name}
          </ListRowButton>
          {(state === 'untrusted' || state === 'changed') && (
            <Chip variant="warn" className={styles.chip}>
              {t(`sshServers.state.${state}`)}
            </Chip>
          )}
        </p>
        <p className={styles.address}>
          <span className={styles.addressText}>{sshAddress(server)}</span>
          {via && <span className={styles.via}>{t('sshServers.via', { name: via })}</span>}
        </p>
      </div>
      <p className={styles.note} title={server.note || undefined}>
        {server.note}
      </p>
      <SshAccessFaces className={styles.access} accounts={accounts} />
      <div className={styles.actions}>
        <Button
          size="small"
          icon={<SquareTerminal />}
          className={styles.compact}
          aria-label={t('sshServers.terminalName', { name: server.name })}
          isPending={terminalAfterTrust && isTesting}
          onPress={openTerminal}
        >
          {t('sshServers.terminal')}
        </Button>
        <Button
          size="small"
          icon={<RefreshCw />}
          className={styles.compact}
          aria-label={t('sshServers.testName', { name: server.name })}
          isPending={isTesting && !terminalAfterTrust}
          onPress={() => {
            setTerminalAfterTrust(false);
            void tests.test(server);
          }}
        >
          {t('sshServers.test')}
        </Button>
        <MenuTrigger>
          <IconButton label={menuLabel} icon={<Ellipsis />} />
          <Menu aria-label={menuLabel}>{items}</Menu>
        </MenuTrigger>
      </div>
      <div className={styles.below}>
        <Collapse isOpen={showsActivity} className={styles.belowItem}>
          {activity && <SshActivityLine activity={activity} accounts={allAccounts} />}
        </Collapse>
        <Collapse isOpen={Boolean(pending)} className={styles.belowItem}>
          {pending && (
            <HostKeyCard
              key={pending.key}
              presented={pending}
              previous={server.hostKey}
              isPending={isTrusting}
              onTrust={() => void trust()}
              onCancel={() => {
                setTerminalAfterTrust(false);
                tests.dismiss(server.id);
              }}
            />
          )}
        </Collapse>
        <Collapse isOpen={Boolean(showsOutcome && result)} className={styles.belowItem}>
          {result && (
            <SshTestOutcome
              result={result}
              isKeyNotInstalled={server.auth.kind === 'key' && server.auth.origin === 'generated'}
              actions={
                <Button size="small" variant="primary" onPress={edit}>
                  {t('sshServers.edit')}
                </Button>
              }
            />
          )}
        </Collapse>
      </div>
      <ContextMenu state={menuState} aria-label={server.name}>
        {items}
      </ContextMenu>
    </ListRow>
  );
}
