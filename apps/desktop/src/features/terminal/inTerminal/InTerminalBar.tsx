import { MessageCircle, SquareTerminal } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { ChatButton } from '@/features/claudeChat/kit/ChatButton';
import { ICON_SM } from '@/features/claudeChat/kit/icons';
import { sendButtonOf } from '@/features/claudeChat/queue/sendButton';
import { Spinner } from '@/ui/Spinner';
import { goBackToChat } from '../besideChat';
import { type TerminalTab, useTerminalStore } from '../terminalStore';
import styles from './InTerminalBar.module.css';
import { useOwnTerminal } from './whereabouts';

export interface InTerminalBarProps {
  tab: TerminalTab;
  /** The terminal is about to let go of it, and the conversation goes on here. */
  isReturning: boolean;
  /** There is no conversation above it. */
  isAlone: boolean;
  onClose: () => void;
}

/**
 * Stands where the message box was while the conversation goes on in a terminal: nothing can be
 * said here until it is back. The way back closes the terminal; one that is not this window's can
 * only be left where it is.
 */
export function InTerminalBar({ tab, isReturning, isAlone, onClose }: InTerminalBarProps) {
  const { t } = useTranslation();
  const bar = useRef<HTMLElement>(null);
  const terminal = useOwnTerminal(tab);
  const waiting = useChatStore((state) => state.chats[tab.id]?.waiting.length ?? 0);
  const button = useChatStore((state) => sendButtonOf(state.chats[tab.id]));

  useEffect(() => {
    // The box had the keyboard and is gone: it would be left with nothing.
    const active = document.activeElement;
    if (active === document.body || active?.closest('[inert]')) {
      bar.current?.focus({ preventScroll: true });
    }
  }, []);

  const title = t(isReturning ? 'chat.goesOnInTerminal.returning' : 'chat.goesOnInTerminal.title');
  return (
    <section
      ref={bar}
      className={styles.bar}
      data-alone={isAlone || undefined}
      aria-label={title}
      tabIndex={-1}
    >
      <div className={styles.info} role="status">
        <span className={styles.title}>{title}</span>
        {!isReturning && (
          <span className={styles.line}>
            {t(
              terminal
                ? 'chat.goesOnInTerminal.here'
                : waiting > 0
                  ? 'chat.goesOnInTerminal.elsewhereWaiting'
                  : 'chat.goesOnInTerminal.elsewhere',
            )}
          </span>
        )}
        {waiting > 0 && (
          <span className={styles.line}>
            {button
              ? t('chat.goesOnInTerminal.kept', {
                  count: waiting,
                  button: t(`chat.queue.${button}`),
                })
              : t('chat.goesOnInTerminal.queued', { count: waiting })}
          </span>
        )}
      </div>
      <div className={styles.actions}>
        {isReturning ? (
          <Spinner size="small" />
        ) : terminal ? (
          <>
            <ChatButton
              variant="ghost"
              onPress={() => useTerminalStore.getState().activateTab(terminal.slot, terminal.id)}
            >
              <SquareTerminal {...ICON_SM} />
              {t('chat.goesOnInTerminal.look')}
            </ChatButton>
            <ChatButton variant="primary" onPress={() => goBackToChat(terminal.id)}>
              <MessageCircle {...ICON_SM} />
              {t('chat.backToChat')}
            </ChatButton>
          </>
        ) : (
          <ChatButton variant="ghost" onPress={onClose}>
            {t('terminal.closeTab')}
          </ChatButton>
        )}
      </div>
    </section>
  );
}
