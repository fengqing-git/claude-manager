import { useNavigate } from '@tanstack/react-router';
import { FileInput, Plus, Search, Server, SquareTerminal, X } from 'lucide-react';
import { useDeferredValue, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { SHORTCUTS, useShortcuts } from '@/app/shortcuts';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useInstances, useProxies, useSshActivity, useSshServers } from '@/ipc/queries';
import type { SshServer } from '@/ipc/types';
import { SkeletonRows } from '@/lib/motion/SkeletonRows';
import { useListMotion } from '@/lib/motion/useListMotion';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { IconButton } from '@/ui/IconButton';
import { ListGroup } from '@/ui/List';
import { PageHeader } from '@/ui/PageHeader';
import { PageLayout } from '@/ui/PageLayout';
import { TextField } from '@/ui/TextField';
import { DeleteSshServerDialog } from './DeleteSshServerDialog';
import { SshServerRow } from './SshServerRow';
import styles from './SshServersPage.module.css';
import { matchesQuery, routeName } from './sshServer';
import { openSshTerminal } from './terminal/sshTabActions';
import { useSshTerminalStore } from './terminal/sshTerminalStore';

/**
 * The SSH servers the accounts' Claude may use: registered once here, each with its own
 * trusted host key and the accounts allowed to use it.
 */
export function SshServersPage() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const navigate = useNavigate();
  const { data: servers, error, refetch } = useSshServers();
  const { data: instances } = useInstances();
  const { data: proxies } = useProxies();
  // Nothing announces what runs on a server: it is read every few seconds while shown.
  const { data: activity } = useSshActivity(true);
  const openTerminals = useSshTerminalStore((state) => state.order.length);
  const [query, setQuery] = useState('');
  const deferredQuery = useDeferredValue(query);
  const [deleting, setDeleting] = useState<{ server: SshServer; isOpen: boolean } | null>(null);
  const search = useRef<HTMLInputElement>(null);

  const list = servers ?? [];
  const accounts = instances ?? [];
  const shown = list.filter((server) => matchesQuery(server, deferredQuery));
  const motion = useListMotion(servers ? shown : undefined, (server) => server.id);
  const add = () => dialogs.open({ kind: 'sshServerEditor' });
  const importConfig = () => dialogs.open({ kind: 'sshImport' });
  const showTerminals = () => void navigate({ to: '/ssh/terminal' });

  useShortcuts([{ shortcut: SHORTCUTS.find, run: () => search.current?.focus() }]);

  const openTerminal = (server: SshServer) => {
    openSshTerminal(server);
    showTerminals();
  };

  const actions = (
    <>
      {openTerminals > 0 && (
        <Button
          variant="plain"
          icon={<SquareTerminal />}
          aria-label={t('sshServers.openTerminalsLabel', { count: openTerminals })}
          onPress={showTerminals}
        >
          <span className={styles.terminalsLabel}>{t('sshServers.openTerminals')}</span>
          <span className={styles.badge} aria-hidden="true">
            {openTerminals}
          </span>
        </Button>
      )}
      <Button
        icon={<FileInput />}
        className={styles.import}
        aria-label={t('sshServers.importConfig')}
        onPress={importConfig}
      >
        <span className={styles.importLong}>{t('sshServers.importConfig')}</span>
        <span className={styles.importShort} aria-hidden="true">
          {t('sshServers.importShort')}
        </span>
      </Button>
      <Button variant="primary" icon={<Plus />} onPress={add}>
        {t('sshServers.add')}
      </Button>
    </>
  );

  return (
    <PageLayout
      header={
        <PageHeader
          title={t('sshServers.title')}
          meta={list.length > 0 ? t('sshServers.count', { count: list.length }) : undefined}
          actions={list.length > 0 || openTerminals > 0 ? actions : undefined}
        />
      }
    >
      {error && !servers && (
        <ErrorNotice
          error={toApiError(error)}
          title={t('sshServers.loadFailed')}
          retry={() => void refetch()}
        />
      )}
      {!servers && !error && <SkeletonRows label={t('common.loading')} lead="dot" rows={4} />}
      {servers && list.length === 0 && (
        <EmptyState
          icon={<Server />}
          title={t('sshServers.emptyTitle')}
          description={t('sshServers.emptyDescription')}
          actions={
            <>
              <Button variant="primary" icon={<Plus />} onPress={add}>
                {t('sshServers.add')}
              </Button>
              <Button icon={<FileInput />} onPress={importConfig}>
                {t('sshServers.importConfig')}
              </Button>
            </>
          }
        />
      )}
      {list.length > 0 && (
        <div className={styles.list}>
          <TextField
            aria-label={t('sshServers.search')}
            placeholder={t('sshServers.searchPlaceholder')}
            className={styles.search}
            inputRef={search}
            value={query}
            onChange={setQuery}
            onKeyDown={(event) => {
              if (event.key === 'Escape' && query) {
                event.preventDefault();
                setQuery('');
              } else event.continuePropagation();
            }}
            leading={<Search />}
            trailing={
              query ? (
                <IconButton
                  size="small"
                  icon={<X />}
                  label={t('sshServers.clearSearch')}
                  onPress={() => {
                    setQuery('');
                    search.current?.focus();
                  }}
                />
              ) : undefined
            }
            autoComplete="off"
            spellCheck="false"
          />
          {motion.entries.length > 0 ? (
            <ListGroup
              className={styles.group}
              aria-label={t('sshServers.list')}
              {...motion.listProps}
            >
              {motion.entries.map(({ item: server, ...entry }) => (
                <SshServerRow
                  key={entry.key}
                  server={server}
                  via={routeName(server, list, proxies ?? [])}
                  accounts={accounts.filter((view) => server.accounts.includes(view.instance.id))}
                  allAccounts={accounts}
                  activity={activity?.find((entry) => entry.server === server.id)}
                  onOpenTerminal={openTerminal}
                  onDelete={(target) => setDeleting({ server: target, isOpen: true })}
                  motion={motion.rowProps({ item: server, ...entry })}
                />
              ))}
            </ListGroup>
          ) : (
            <p className={styles.noResults} role="status">
              {t('sshServers.noResults', { query: deferredQuery.trim() })}
            </p>
          )}
        </div>
      )}
      {deleting && (
        <DeleteSshServerDialog
          server={deleting.server}
          isOpen={deleting.isOpen}
          onOpenChange={(isOpen) => setDeleting((current) => current && { ...current, isOpen })}
        />
      )}
    </PageLayout>
  );
}
