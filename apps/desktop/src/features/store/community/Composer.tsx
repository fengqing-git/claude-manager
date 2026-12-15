import { ArrowUp, X } from 'lucide-react';
import { type KeyboardEvent, type Ref, useId, useLayoutEffect, useRef } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { UserAvatar } from '@/features/membership/UserAvatar';
import { useAuthStatus } from '@/ipc/queries';
import styles from './Composer.module.css';
import { LIMITS, textLength } from './memberText';

const MAX_LINES_HEIGHT = 132;
/** The count shows once a comment nears the limit. */
const COUNT_FROM = LIMITS.comment - 200;

/** Grows with what is written, up to a few lines, then scrolls. */
function useAutoHeight(value: string) {
  const ref = useRef<HTMLTextAreaElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: measures again whenever the text changes
  useLayoutEffect(() => {
    const area = ref.current;
    if (!area) return;
    area.style.height = 'auto';
    area.style.height = `${Math.min(area.scrollHeight, MAX_LINES_HEIGHT)}px`;
  }, [value]);
  return ref;
}

/**
 * Writes a comment, or a reply to the one chosen: Return sends, Shift-Return starts a line,
 * Escape stops replying.
 */
export function Composer({
  value,
  onChange,
  replyTo,
  onCancelReply,
  onSend,
  error,
  inputRef,
}: {
  value: string;
  onChange: (value: string) => void;
  /** The name of whom the reply answers. */
  replyTo: string | null;
  onCancelReply: () => void;
  onSend: () => void;
  error: string | null;
  inputRef?: Ref<HTMLTextAreaElement>;
}) {
  const { t } = useTranslation();
  const user = useAuthStatus().data?.user;
  const area = useAutoHeight(value);
  const countId = useId();
  const errorId = useId();
  const length = textLength(value);
  const tooLong = length > LIMITS.comment;
  const canSend = length > 0 && !tooLong;

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === 'Escape' && replyTo) {
      event.preventDefault();
      onCancelReply();
      return;
    }
    // Return while choosing characters in an input method belongs to the input method.
    if (event.key !== 'Enter' || event.shiftKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    if (canSend) onSend();
  };

  return (
    <div className={styles.wrap}>
      {replyTo && (
        <div className={styles.replyTo}>
          <span className={styles.replyChip}>
            {t('storeCommunity.composer.replyTo')} <b>@{replyTo}</b>
            <AriaButton
              className={styles.replyCancel}
              aria-label={t('storeCommunity.composer.cancelReply')}
              onPress={onCancelReply}
            >
              <X aria-hidden="true" />
            </AriaButton>
          </span>
        </div>
      )}
      <div className={styles.row}>
        <UserAvatar user={user} size={28} />
        <div
          className={styles.field}
          data-ready={canSend || undefined}
          data-invalid={tooLong || undefined}
        >
          <textarea
            ref={(element) => {
              area.current = element;
              if (typeof inputRef === 'function') inputRef(element);
              else if (inputRef) inputRef.current = element;
            }}
            className={styles.input}
            rows={1}
            value={value}
            placeholder={
              replyTo
                ? t('storeCommunity.composer.replyPlaceholder', { name: replyTo })
                : t('storeCommunity.composer.placeholder')
            }
            aria-label={
              replyTo
                ? t('storeCommunity.composer.replyLabel', { name: replyTo })
                : t('storeCommunity.composer.label')
            }
            aria-describedby={
              [length >= COUNT_FROM ? countId : '', error ? errorId : '']
                .filter(Boolean)
                .join(' ') || undefined
            }
            aria-invalid={tooLong || undefined}
            onChange={(event) => onChange(event.target.value)}
            onKeyDown={onKeyDown}
          />
          {length >= COUNT_FROM && (
            <span id={countId} className={styles.count} data-over={tooLong || undefined}>
              {t('storeCommunity.count', { count: length, limit: LIMITS.comment })}
            </span>
          )}
          <AriaButton
            className={styles.send}
            aria-label={t('storeCommunity.composer.send')}
            isDisabled={!canSend}
            onPress={onSend}
          >
            <ArrowUp aria-hidden="true" />
          </AriaButton>
        </div>
      </div>
      {error && (
        <p id={errorId} className={styles.error} role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
