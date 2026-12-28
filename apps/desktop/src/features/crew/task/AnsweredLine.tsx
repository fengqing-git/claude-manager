import { ChevronRight } from 'lucide-react';
import { type ReactNode, type RefObject, useLayoutEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenOnFind } from '@/features/claudeChat/find/findReveal';
import styles from './AnsweredLine.module.css';

/** Whether `words`, an inline box that says `text`, take more than one line of `room`, or would. */
function useIsLong(
  room: RefObject<HTMLElement | null>,
  words: RefObject<HTMLElement | null>,
  text: string,
): boolean {
  const [isLong, setIsLong] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `text` is what changes the fit.
  useLayoutEffect(() => {
    const line = room.current;
    if (!line) return;
    // Folded, they stand on one line, however wide; opened, on as many as they take.
    const measure = () =>
      setIsLong(
        (words.current?.getClientRects().length ?? 0) > 1 ||
          (words.current?.getBoundingClientRect().width ?? 0) > line.getBoundingClientRect().width,
      );
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(line);
    return () => observer.disconnect();
  }, [room, words, text]);
  return isLong;
}

/**
 * What the words under it answer: the question the member asked, on one quiet line. One that does
 * not fit is a press away.
 */
export function AnsweredLine({
  id,
  question,
}: {
  /** The row it is in; left out inside a row that holds several messages. */
  id?: string | undefined;
  question: string;
}) {
  const { t } = useTranslation();
  const room = useRef<HTMLDivElement>(null);
  const words = useRef<HTMLSpanElement>(null);
  const [isOpen, setIsOpen] = useState(false);
  useOpenOnFind(() => setIsOpen(true), id);
  const text = t('crewTask.answered', { question });
  const isLong = useIsLong(room, words, text);
  const said = (
    <span className={styles.clip} data-open={isOpen || undefined}>
      <span ref={words}>{text}</span>
    </span>
  );
  return (
    <div ref={room} className={styles.room}>
      {isLong ? (
        <button
          type="button"
          className={styles.line}
          aria-expanded={isOpen}
          onClick={() => setIsOpen(!isOpen)}
        >
          {said}
          <ChevronRight
            size={13}
            strokeWidth={2}
            className={styles.chevron}
            data-open={isOpen || undefined}
            aria-hidden="true"
          />
        </button>
      ) : (
        <p className={styles.line}>{said}</p>
      )}
    </div>
  );
}

/** The same above a message that says nothing of it by itself: the person's own. */
export function AnsweredMessage({
  id,
  question,
  children,
}: {
  id?: string | undefined;
  question: string;
  children: ReactNode;
}) {
  return (
    <div className={styles.message} data-item-id={id}>
      <AnsweredLine id={id} question={question} />
      {children}
    </div>
  );
}
