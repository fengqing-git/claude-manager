import { ArrowUp, Square } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { shortcutLabel } from '@/lib/platform';
import { stopTurn } from './bridgeSession';
import { ChatTooltip } from './kit/ChatTooltip';
import styles from './SendControls.module.css';

const SEND_NOW_KEYS = '⌘↩';

/**
 * The one button at the end of the message box. While Claude works and nothing is typed it stops
 * the turn; anything typed makes it Send again, which then waits its turn. It stays the same
 * button throughout, so focus stays on it while it changes. Right after a send it stays Send
 * (`isHolding`), so the second click of a double click never stops the turn.
 */
export function SendControls({
  tabId,
  isWorking,
  hasDraft,
  isHolding = false,
  waiting,
  isFull,
  canSend,
  onSend,
}: {
  tabId: string;
  isWorking: boolean;
  /** Anything is in the box, text or images, even what cannot be sent yet. */
  hasDraft: boolean;
  /** A send just went out: Stop waits a moment, out of reach of a second click. */
  isHolding?: boolean;
  /** Messages in the waiting list, which Stop leaves where they are. */
  waiting: number;
  isFull: boolean;
  canSend: boolean;
  onSend: () => void;
}) {
  const { t } = useTranslation();
  const isStop = isWorking && !hasDraft && !isHolding;
  const name = isStop ? t('chat.stop') : isWorking ? t('chat.queueSend') : t('chat.send');
  const description = isStop
    ? waiting > 0
      ? t('chat.stopHint')
      : undefined
    : isFull
      ? t('chat.queue.full')
      : isWorking
        ? t('chat.queueSendHint', { keys: shortcutLabel(SEND_NOW_KEYS) })
        : t('chat.sendHint');
  return (
    <ChatTooltip content={name} description={description} keys={isStop ? 'esc' : undefined}>
      <Button
        className={styles.send}
        data-kind={isStop ? 'stop' : 'send'}
        aria-label={name}
        isDisabled={!isStop && !canSend}
        onPress={isStop ? () => stopTurn(tabId) : onSend}
      >
        <ArrowUp className={styles.arrow} size={16} strokeWidth={2.4} aria-hidden="true" />
        <Square
          className={styles.square}
          size={11}
          fill="currentColor"
          strokeWidth={0}
          aria-hidden="true"
        />
      </Button>
    </ChatTooltip>
  );
}
