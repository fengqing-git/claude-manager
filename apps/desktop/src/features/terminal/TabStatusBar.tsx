import { MonitorDown, Play, RotateCw, X } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sendButtonOf } from '@/features/claudeChat/queue/sendButton';
import { Button } from '@/ui/Button';
import styles from './TabStatusBar.module.css';
import { type TabEndProps, tabEndOf } from './tabEnd';

/**
 * Shown under an ended session: why it ended, and the way back. A conversation the daemon stopped
 * rebuilding goes on with 「繼續」, as one a host of the background service held does. What still
 * waits in the conversation's queue is sent as it goes on, and the bar says so; what was not
 * sent, or a used-up limit keeps, takes one press more. `note` is what else there is to say of it.
 */
export function TabStatusBar({
  tab,
  chatEnded = null,
  recovery = null,
  isChecking = false,
  note,
  onReopen,
  onClose,
}: TabEndProps & { note?: ReactNode }) {
  const { t } = useTranslation();
  const { message, isGivenUp, isTakenOver } = tabEndOf(t, { tab, chatEnded, recovery });
  const goesOn = tab.held?.kind === 'ended' || isGivenUp;
  const queued = useChatStore((state) =>
    goesOn && tab.id ? (state.chats[tab.id]?.waiting.length ?? 0) : 0,
  );
  const button = useChatStore((state) => sendButtonOf(state.chats[tab.id ?? '']));
  // A tab the background service held goes on where it was, or comes back to this window.
  const action = isTakenOver
    ? { label: t('terminal.held.takeBack'), icon: <MonitorDown /> }
    : goesOn
      ? { label: t('terminal.held.continue'), icon: <Play /> }
      : { label: t('terminal.reopen'), icon: <RotateCw /> };
  return (
    <div className={styles.bar} role="status">
      {/* Why it stopped is worth a second line rather than an ellipsis. */}
      <span
        className={styles.message}
        data-wraps={isGivenUp || queued > 0 || note != null || undefined}
      >
        {message}
        {queued > 0 && (
          <span className={styles.more}>
            {button
              ? t('terminal.held.kept', { count: queued, button: t(`chat.queue.${button}`) })
              : t('terminal.held.queued', { count: queued })}
          </span>
        )}
        {note != null && <span className={styles.more}>{note}</span>}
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
