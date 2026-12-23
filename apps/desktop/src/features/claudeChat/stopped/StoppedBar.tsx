import { MonitorDown, Play } from 'lucide-react';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { type TabEndProps, tabEndOf } from '@/features/terminal/tabEnd';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { Spinner } from '@/ui/Spinner';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { sendButtonOf } from '../queue/sendButton';
import styles from './StoppedBar.module.css';

function barId(tabId: string): string {
  return `stopped-bar-${tabId}`;
}

/**
 * The bar itself rather than its button: a stray Enter should not start Claude. False when the
 * tab shows none.
 */
export function focusStoppedBar(tabId: string): boolean {
  const bar = document.getElementById(barId(tabId));
  bar?.focus({ preventScroll: true });
  return bar !== null;
}

/**
 * Stands where the message box was once the tab's conversation is over: why it ended, what waits
 * to be sent, and the way on. Until its session has gone there is nothing to go on from yet.
 */
export function StoppedBar({
  tab,
  chatEnded = null,
  recovery = null,
  isChecking = false,
  onReopen,
  onClose,
}: TabEndProps & { tab: TerminalTab }) {
  const { t } = useTranslation();
  const { message, isPlain, isTakenOver } = tabEndOf(t, { tab, chatEnded, recovery });
  const isSaidAlone = isPlain || isTakenOver;
  const Icon = isTakenOver ? MonitorDown : Play;
  const title = isSaidAlone ? message : t('chat.stopped.title');
  // In another window the conversation goes on, and what waits there with it.
  const waiting = useChatStore((state) =>
    isTakenOver ? 0 : (state.chats[tab.id]?.waiting.length ?? 0),
  );
  // What was not sent, or a used-up limit keeps, is not sent by going on.
  const button = useChatStore((state) => sendButtonOf(state.chats[tab.id]));

  // biome-ignore lint/correctness/useExhaustiveDependencies: only on the way in.
  useEffect(() => {
    // The box had the keyboard and is gone: it would be left with nothing.
    const active = document.activeElement;
    if (active === document.body || active?.closest('[inert]')) focusStoppedBar(tab.id);
  }, []);

  return (
    <section id={barId(tab.id)} className={styles.bar} aria-label={title} tabIndex={-1}>
      <div className={styles.info} role="status">
        <span className={styles.title}>{title}</span>
        {!isSaidAlone && <span className={styles.line}>{message}</span>}
        {waiting > 0 && (
          <span className={styles.line}>
            {button
              ? t('terminal.held.kept', { count: waiting, button: t(`chat.queue.${button}`) })
              : t('terminal.held.queued', { count: waiting })}
          </span>
        )}
      </div>
      <div className={styles.actions}>
        <ChatButton variant="ghost" onPress={onClose}>
          {t('terminal.closeTab')}
        </ChatButton>
        <ChatButton
          variant="primary"
          isDisabled={tab.phase !== 'exited'}
          isPending={isChecking}
          onPress={onReopen}
        >
          {isChecking ? <Spinner size="small" /> : <Icon {...ICON_SM} />}
          {t(isTakenOver ? 'terminal.held.takeBack' : 'terminal.held.continue')}
        </ChatButton>
      </div>
    </section>
  );
}
