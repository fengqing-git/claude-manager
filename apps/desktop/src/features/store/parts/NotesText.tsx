import { ChevronDown } from 'lucide-react';
import { type CSSProperties, useLayoutEffect, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import styles from './NotesText.module.css';

export interface NotesTextProps {
  /** Plain text that may hold line breaks: someone else's words, never read as markup. */
  text: string;
  /** Lines shown before 「更多」. */
  lines?: number;
  className?: string;
}

/** A publisher's notes as they wrote them, line breaks kept; a long one opens with 「更多」. */
export function NotesText({ text, lines = 4, className }: NotesTextProps) {
  const { t } = useTranslation();
  const body = useRef<HTMLParagraphElement>(null);
  const [isLong, setIsLong] = useState(false);
  const [isOpen, setIsOpen] = useState(false);

  // biome-ignore lint/correctness/useExhaustiveDependencies: measure again for new text.
  useLayoutEffect(() => {
    const element = body.current;
    if (!element || isOpen) return;
    const measure = () => setIsLong(element.scrollHeight > element.clientHeight + 1);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [text, isOpen]);

  return (
    <div className={classNames(styles.notes, className)}>
      <p
        ref={body}
        className={styles.text}
        data-clamped={!isOpen || undefined}
        style={{ '--_lines': lines } as CSSProperties}
      >
        {text}
      </p>
      {isLong && !isOpen && (
        <Button className={styles.more} onPress={() => setIsOpen(true)}>
          {t('store.page.more')}
          <ChevronDown aria-hidden="true" />
        </Button>
      )}
    </div>
  );
}
