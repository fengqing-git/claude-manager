import { ChevronRight } from 'lucide-react';
import { type ReactNode, useId, useRef, useState } from 'react';
import { ICON_SM } from '../kit/icons';
import styles from './StretchHead.module.css';
import type { Detail } from './stretchWords';

/** Cut short, or left out where the panel is narrow. */
const isCut = (part: HTMLElement) =>
  part.scrollWidth > part.clientWidth || (part.clientWidth === 0 && part.textContent !== '');

/**
 * The 28px line of a run of calls: its picture, what was done, quieter what it is at or what came
 * of it, and on the right the numbers. All of it opens and closes what is under it, but for the
 * buttons among its numbers.
 */
export function StretchHead({
  id,
  icon,
  tone,
  title,
  detail,
  note,
  isOpen,
  controls,
  onToggle,
  children,
}: {
  id: string;
  icon: ReactNode;
  tone?: 'bad';
  title: string;
  detail: Detail;
  /** What a picture on the line stands for, told to a pointer that rests on it. */
  note?: string;
  isOpen: boolean;
  controls: string;
  onToggle: () => void;
  /** The right of the line: its numbers and how it ended. */
  children: ReactNode;
}) {
  const mark = useId();
  const words = useId();
  const about = useId();
  const numbers = useId();
  const line = useRef<HTMLDivElement>(null);
  const [hint, setHint] = useState('');
  const tell = () => {
    const parts = [...(line.current?.querySelectorAll<HTMLElement>('[data-fits]') ?? [])];
    const whole = parts.some(isCut) ? [title, detail.text] : [];
    setHint([...whole, note].filter(Boolean).join('\n'));
  };
  return (
    <div ref={line} className={styles.line} data-open={isOpen || undefined}>
      <button
        type="button"
        id={id}
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={controls}
        aria-labelledby={`${mark} ${words} ${numbers}`}
        aria-describedby={detail.text ? about : undefined}
        title={hint || undefined}
        onPointerEnter={tell}
        onPointerLeave={() => setHint('')}
        onClick={onToggle}
      >
        <span id={mark} className={styles.icon} data-tone={tone}>
          {icon}
        </span>
        <span id={words} className={styles.title} data-fits="">
          {title}
        </span>
        <ChevronRight {...ICON_SM} className={styles.chevron} />
      </button>
      {/* It changes with every call: read with the line, not announced each time. What it says is
          said again under the line, where find looks for it. */}
      <span
        id={about}
        className={styles.detail}
        data-code={detail.isCode || undefined}
        data-bad={detail.isBad || undefined}
        data-find-skip=""
        data-fits=""
        aria-live="off"
      >
        {detail.text}
      </span>
      <span id={numbers} className={styles.meta} aria-live="off">
        {children}
      </span>
    </div>
  );
}
