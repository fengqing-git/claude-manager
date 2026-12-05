import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { TextArea } from '@/ui/TextArea';
import { mayMove } from '../../motion/motion';
import { TalkButton } from '../../ui/TalkButton';
import styles from './ReplyBox.module.css';
import { closeReply, setDraft, takeFocus, useReplies } from './useReplies';

/**
 * The person's own words under a card: Return sends them, Shift-Return breaks the line, Escape
 * puts the box away and keeps what was typed.
 */
export function ReplyBox({
  card,
  label,
  placeholder,
  isSending,
  onSend,
  onClose,
}: {
  card: string;
  /** What a screen reader hears of the field. */
  label: string;
  placeholder: string;
  isSending: boolean;
  onSend: (text: string) => void;
  /** After the box is put away, to give the keyboard back. */
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const draft = useReplies((state) => state.drafts[card] ?? '');
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!takeFocus(card)) return;
    box.current?.querySelector('textarea')?.focus({ preventScroll: true });
    // Opened low in the tray, the box and its buttons would be out of sight.
    box.current?.scrollIntoView?.({ block: 'nearest', behavior: mayMove() ? 'smooth' : 'auto' });
  }, [card]);
  const send = () => {
    const text = draft.trim();
    if (text !== '' && !isSending) onSend(text);
  };
  const close = () => {
    closeReply(card);
    onClose();
  };
  return (
    <div ref={box} className={styles.reply}>
      <TextArea
        className={styles.field}
        aria-label={label}
        placeholder={placeholder}
        rows={2}
        value={draft}
        onChange={(text) => setDraft(card, text)}
        onKeyDown={(event) => {
          if (isComposing(event)) return;
          if (event.key === 'Escape') {
            event.preventDefault();
            close();
            return;
          }
          if (event.key !== 'Enter' || event.shiftKey) return;
          event.preventDefault();
          send();
        }}
      />
      <div className={styles.foot}>
        <TalkButton size="small" onPress={close}>
          {t('common.cancel')}
        </TalkButton>
        <TalkButton
          size="small"
          variant="primary"
          isPending={isSending}
          isDisabled={draft.trim() === ''}
          onPress={send}
        >
          {t('crewRail.tray.send')}
        </TalkButton>
      </div>
    </div>
  );
}
