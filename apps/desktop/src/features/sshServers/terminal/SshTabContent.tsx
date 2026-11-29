import { Pencil, RotateCw, X } from 'lucide-react';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import styles from '@/features/terminal/TabContent.module.css';
import { TabStatusBar } from '@/features/terminal/TabStatusBar';
import { reconnectTerminal } from '@/features/terminal/terminalRegistry';
import { useSshServer } from '@/ipc/queries';
import type { ApiError, SshServer } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Spinner } from '@/ui/Spinner';
import { HostKeyCard } from '../HostKeyCard';
import { SshTestOutcome } from '../SshTestOutcome';
import { pendingHostKey } from '../sshServer';
import {
  isHostKeyError,
  useAcceptedHostKey,
  useIsTestingSsh,
  useSshTestResult,
  useSshTests,
} from '../useSshTests';
import { SshTerminalView, useSshSessionTarget } from './SshTerminalView';
import { closeSshTab } from './sshTabActions';
import type { SshTerminalTab } from './sshTerminalStore';

/**
 * A shell refused for its host key asks the question right here: the server's key is looked
 * up, compared and trusted in place, and the shell opens again.
 */
function TrustInPlace({
  server,
  error,
  title,
  onTrusted,
}: {
  server: SshServer;
  error: ApiError;
  title: string;
  onTrusted: () => void;
}) {
  const { t } = useTranslation();
  const tests = useSshTests();
  const result = useSshTestResult(server);
  const accepted = useAcceptedHostKey(server.id);
  const isTesting = useIsTestingSsh(server.id);
  const [dismissed, setDismissed] = useState(false);
  const [isTrusting, setTrusting] = useState(false);
  const [asked, setAsked] = useState(false);
  const { test } = tests;

  // Asked once, when the tab fails; the server's later changes don't ask again.
  useEffect(() => {
    if (asked) return;
    setAsked(true);
    void test(server);
  }, [asked, server, test]);

  const pending = pendingHostKey(result, accepted);
  if (dismissed) return <ErrorNotice error={error} title={title} />;
  if (pending) {
    return (
      <HostKeyCard
        key={pending.key}
        presented={pending}
        previous={server.hostKey}
        isPending={isTrusting}
        onCancel={() => setDismissed(true)}
        onTrust={async () => {
          setTrusting(true);
          const answer = await tests.trust(server, pending.key);
          setTrusting(false);
          if (!isHostKeyError(answer.error)) onTrusted();
        }}
      />
    );
  }
  if (isTesting || !result) {
    return (
      <div className={styles.connecting} role="status">
        <Spinner />
        <span>{t('sshServers.result.testing')}</span>
      </div>
    );
  }
  return result.isOk ? (
    <ErrorNotice error={error} title={title} />
  ) : (
    <SshTestOutcome result={result} />
  );
}

/** One SSH tab: the terminal, plus the wait while it connects or what ended it. */
export function SshTabContent({ tab }: { tab: SshTerminalTab }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const server = useSshServer(tab.server);
  const target = useSshSessionTarget();
  const reopen = () => reconnectTerminal(tab.id, target, { kind: 'ssh', server: tab.server });
  const close = () => closeSshTab(tab.id);
  const name = server?.name ?? tab.name;

  if (tab.phase === 'failed' && tab.error) {
    const title = t('sshServers.terminals.failedTitle', { name });
    return (
      <div className={styles.failure}>
        {server && isHostKeyError(tab.error) ? (
          <TrustInPlace server={server} error={tab.error} title={title} onTrusted={reopen} />
        ) : (
          <ErrorNotice error={tab.error} title={title} />
        )}
        <div className={styles.failureActions}>
          {server && (
            <Button
              size="small"
              icon={<Pencil />}
              onPress={() => dialogs.open({ kind: 'sshServerEditor', serverId: server.id })}
            >
              {t('sshServers.terminals.editServer')}
            </Button>
          )}
          {server && (
            <Button size="small" icon={<RotateCw />} onPress={reopen}>
              {t('common.retry')}
            </Button>
          )}
          <Button size="small" variant="plain" icon={<X />} onPress={close}>
            {t('terminal.closeTab')}
          </Button>
        </div>
      </div>
    );
  }

  return (
    <div className={styles.content}>
      <SshTerminalView tab={tab} />
      {(tab.phase === 'connecting' || tab.phase === 'starting') && (
        <div className={styles.overlay}>
          <div className={styles.connecting} role="status">
            <Spinner />
            <span>{t('sshServers.terminals.connecting', { name })}</span>
          </div>
        </div>
      )}
      {tab.phase === 'exited' && (
        <TabStatusBar tab={tab} onReopen={server ? reopen : close} onClose={close} />
      )}
    </div>
  );
}
