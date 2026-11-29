import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import type { ChatItem } from '../chatModel';
import { hostEndedKey, hostResumedKey } from '../hosting/hostEnded';
import { ChatTooltip } from '../kit/ChatTooltip';
import styles from './ResumedMark.module.css';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

/** When it went on, worded as the tooltip opens: today's time alone, another day's with its date. */
function ResumedAt({ at }: { at: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  return t('chat.host.resumedAt', { time: format.clock(at) });
}

/**
 * Where the conversation went on after it stopped while the app was away: a hairline across the
 * conversation with a few quiet words in the middle. Hovering the words tells the whole reason
 * and when; a screen reader hears all of it as the separator's name.
 */
export function ResumedMark({ item }: { item: Notice }) {
  const { t } = useTranslation();
  const format = useFormat();
  const label = t(hostResumedKey(item.detail));
  const reason = t(hostEndedKey(item.detail));
  const { at } = item;
  const name =
    at === undefined
      ? t('chat.host.resumedName', { label, reason })
      : t('chat.host.resumedNameAt', { label, reason, time: format.clock(at) });
  return (
    // biome-ignore lint/a11y/useSemanticElements: a separator with words in its middle; <hr> holds none
    <div
      role="separator"
      aria-label={name}
      className={styles.mark}
      data-item-id={item.id}
      data-resumed
    >
      <span className={styles.rule} />
      <ChatTooltip
        content={at === undefined ? reason : <ResumedAt at={at} />}
        description={at === undefined ? undefined : reason}
      >
        <Focusable excludeFromTabOrder>
          <span role="img" aria-label={label} className={styles.label}>
            {label}
          </span>
        </Focusable>
      </ChatTooltip>
      <span className={styles.rule} />
    </div>
  );
}
