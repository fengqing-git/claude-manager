import { MonitorDown, Play, RotateCw, X } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { hostEndedKey } from '@/features/claudeChat/hostSeam';
import type { ChatHostRecovery, ChatRecoveryCause } from '@/ipc/types';
import { Button } from '@/ui/Button';
import styles from './TabStatusBar.module.css';
import type { HeldEnd, HeldState, TerminalTab } from './terminalStore';

/** Why a held tab's programs went while the app was away; a program that exited says so plainly. */
const INTERRUPTIONS = {
  instance_stopping: 'terminal.held.accountStopped',
  idle: 'terminal.held.idle',
  daemon_restarted: 'terminal.held.serviceRestarted',
  claude_desktop: 'terminal.held.claudeDesktop',
  otherVersion: 'terminal.held.otherVersion',
} as const satisfies Record<Exclude<HeldEnd, 'exited'>, string>;

/** What broke last under a conversation the daemon stopped rebuilding. */
const RECOVERY_CAUSES = {
  runnerFailed: 'chat.recovery.cause.runnerFailed',
  bridgeEnded: 'chat.recovery.cause.bridgeEnded',
  claudeEnded: 'chat.recovery.cause.claudeEnded',
  startFailed: 'chat.recovery.cause.startFailed',
  unknown: 'chat.recovery.cause.unknown',
} as const satisfies Record<ChatRecoveryCause, string>;

/**
 * Shown under an ended session: why it ended, and the way back. `chatEnded` is why a chat tab's
 * conversation stopped while the app was away, as the chat view tells it; `recovery`, that the
 * daemon stopped rebuilding it after it broke too often, which 「繼續」 takes up again. What still
 * waits in the conversation's queue is sent as it goes on, and the bar says so.
 */
export function TabStatusBar({
  tab,
  chatEnded = null,
  recovery = null,
  isChecking = false,
  onReopen,
  onClose,
}: {
  tab: Pick<TerminalTab, 'endedByStop' | 'exitCode'> & { id?: string; held?: HeldState };
  chatEnded?: string | null;
  recovery?: ChatHostRecovery | null;
  /** Where the conversation is open is being looked up, before it goes on here. */
  isChecking?: boolean;
  onReopen: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { held } = tab;
  const isStopped = recovery?.state === 'stopped' && held?.kind !== 'takenOver';
  const message = isStopped
    ? t('chat.recovery.stopped', {
        attempt: recovery.attempt,
        cause: t(RECOVERY_CAUSES[recovery.cause] ?? RECOVERY_CAUSES.unknown),
      })
    : held?.kind === 'takenOver'
      ? t('terminal.held.takenOver')
      : held?.kind === 'ended'
        ? chatEnded !== null
          ? t(hostEndedKey(chatEnded))
          : held.reason === 'exited'
            ? t('terminal.exitedOk')
            : t(INTERRUPTIONS[held.reason])
        : tab.endedByStop
          ? t('terminal.endedByStop')
          : tab.exitCode === null || tab.exitCode === 0
            ? t('terminal.exitedOk')
            : t('terminal.exited', { code: tab.exitCode });
  const goesOn = held?.kind === 'ended' || isStopped;
  const queued = useChatStore((state) =>
    goesOn && tab.id ? (state.chats[tab.id]?.waiting.length ?? 0) : 0,
  );
  // A tab the background service held goes on where it was, or comes back to this window.
  const action =
    held?.kind === 'takenOver'
      ? { label: t('terminal.held.takeBack'), icon: <MonitorDown /> }
      : goesOn
        ? { label: t('terminal.held.continue'), icon: <Play /> }
        : { label: t('terminal.reopen'), icon: <RotateCw /> };
  return (
    <div className={styles.bar} role="status">
      {/* Why it stopped is worth a second line rather than an ellipsis. */}
      <span className={styles.message} data-wraps={isStopped || queued > 0 || undefined}>
        {message}
        {queued > 0 && (
          <span className={styles.queued}>{t('terminal.held.queued', { count: queued })}</span>
        )}
      </span>
      <Button size="small" icon={action.icon} isPending={isChecking} onPress={onReopen}>
        {action.label}
      </Button>
      <Button size="small" variant="plain" icon={<X />} onPress={onClose}>
        {t('terminal.closeTab')}
      </Button>
    </div>
  );
}
