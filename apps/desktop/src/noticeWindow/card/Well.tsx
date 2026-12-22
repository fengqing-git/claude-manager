import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commandParts } from '@/features/crew/task/commandText';
import type { DeskNotice } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './Well.module.css';

/** As high as it gets while a yes may be given: the daemon's ten full lines, wrapped. */
const MOST_ROOMY = 270;
const MOST = 164;
/** As in the stylesheet: a line, the space around the text, and what shows of one cut short. */
const LINE = 18;
const PADDING = 9;
const CUT_LINES = 5;

export interface Content {
  text: string;
  /** What runs: every character counts, and is shown as one. */
  isCommand: boolean;
}

/** What a decision is about, word for word. */
export function contentOf({ body }: DeskNotice): Content | null {
  switch (body.kind) {
    case 'approval':
    case 'handIn':
      return { text: body.text, isCommand: true };
    case 'plan':
    case 'subSession':
      return { text: body.text, isCommand: false };
    default:
      return null;
  }
}

export interface WellProps {
  content: Content;
  /** The daemon sent only the start of it. */
  isCut: boolean;
  /** A yes may be given here, so it takes the room it needs to show whole. */
  isRoomy: boolean;
  /** Whether every line of it is in sight, told before the page is drawn. */
  onWhole: (isWhole: boolean) => void;
}

/** What is asked for, in full where it fits. Where not, it says how much is missing. */
export function Well({ content, isCut, isRoomy, onWhole }: WellProps) {
  const { t } = useTranslation();
  const text = useRef<HTMLPreElement>(null);
  const [rest, setRest] = useState(0);
  const parts = useMemo(() => commandParts(content.text), [content.text]);
  const most = isRoomy ? MOST_ROOMY : MOST;

  useLayoutEffect(() => {
    const measure = () => {
      if (!text.current) return;
      const height = text.current.scrollHeight;
      const isWhole = !isCut && height <= most + 1;
      const lines = Math.round((height - 2 * PADDING) / LINE);
      setRest(isWhole ? 0 : Math.max(1, lines - CUT_LINES));
      onWhole(isWhole);
    };
    measure();
    const observer = new ResizeObserver(measure);
    if (text.current) observer.observe(text.current);
    return () => observer.disconnect();
  }, [isCut, most, onWhole]);

  return (
    <div className={styles.well} style={{ maxHeight: most }} data-short={rest > 0 || undefined}>
      <pre ref={text} className={classNames(styles.text, content.isCommand && styles.command)}>
        {parts.map((part, index) =>
          part.isHidden ? (
            // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one text never move.
            <span key={index} className={styles.hidden}>
              {part.text}
            </span>
          ) : (
            part.text
          ),
        )}
      </pre>
      {rest > 0 && (
        <p className={styles.rest}>
          {isCut ? t('notices.cut') : t('notices.moreLines', { count: rest })}
        </p>
      )}
    </div>
  );
}
