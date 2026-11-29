import { ChevronDown, ChevronRight } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenOnFind } from './find/findReveal';
import { ICON_SM } from './kit/icons';
import { stillWhenUnseen } from './kit/stillWhenUnseen';
import styles from './ThinkingRow.module.css';

const NO_ITEMS: readonly string[] = [];

/** What the model thought on its way to an answer, tucked away unless asked for. */
export function ThinkingRow({
  itemId,
  text,
  isStreaming,
  isInCard,
}: {
  /** The conversation's item it draws; find opens it when a match is inside. */
  itemId?: string;
  text: string;
  isStreaming?: boolean;
  isInCard?: boolean;
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const panel = useId();
  useOpenOnFind(() => setIsOpen(true), itemId ?? NO_ITEMS);
  const label = isStreaming ? t('chat.thinkingLive') : t('chat.thinking');
  return (
    <div
      ref={isStreaming ? stillWhenUnseen : undefined}
      className={styles.thinking}
      data-item-id={itemId}
      data-streaming={isStreaming || undefined}
      data-card={isInCard || undefined}
    >
      <button
        type="button"
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={panel}
        onClick={() => setIsOpen((open) => !open)}
      >
        <span className={styles.label}>{label}</span>
        {isOpen ? <ChevronDown {...ICON_SM} /> : <ChevronRight {...ICON_SM} />}
      </button>
      {isOpen && (
        // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
        <section id={panel} className={styles.body} aria-label={label} tabIndex={0}>
          {text}
        </section>
      )}
    </div>
  );
}
