import { ChevronRight } from 'lucide-react';
import { Fragment, type ReactNode, useId, useRef } from 'react';
import { ICON_SM } from '../kit/icons';
import { useHint } from '../kit/useHint';
import type { TailPart } from '../subSession/switchWords';
import styles from './StretchHead.module.css';
import type { Detail } from './stretchWords';

const NO_TAIL: readonly TailPart[] = [];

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
  tail = NO_TAIL,
  detail,
  unsaid,
  note,
  isOpen,
  isSaidBelow,
  controls,
  onToggle,
  children,
}: {
  id: string;
  icon: ReactNode;
  tone?: 'bad';
  title: string;
  /** How the title goes on: never cut before the title itself is. */
  tail?: readonly TailPart[];
  detail: Detail;
  /** The command its title says only in part, whole: told to a pointer that rests on the line. */
  unsaid?: string | null;
  /** What a picture on the line stands for, told the same way. */
  note?: string;
  isOpen: boolean;
  /** What is under the open line says its title again: find marks that one. */
  isSaidBelow?: boolean;
  controls: string;
  onToggle: () => void;
  /** The right of the line: its numbers and how it ended. */
  children: ReactNode;
}) {
  const mark = useId();
  const words = useId();
  const rest = useId();
  const about = useId();
  const numbers = useId();
  const line = useRef<HTMLDivElement>(null);
  const hint = useHint(() => {
    const parts = [...(line.current?.querySelectorAll<HTMLElement>('[data-fits]') ?? [])];
    const said = [title, ...tail.map(({ join, text }) => `${join}${text}`)].join('');
    const whole = parts.some(isCut) ? [unsaid ?? said, detail.text] : [unsaid];
    return [...whole, note].filter(Boolean).join('\n');
  });
  return (
    <div ref={line} className={styles.line} data-open={isOpen || undefined}>
      <button
        type="button"
        id={id}
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={controls}
        aria-labelledby={[mark, words, ...(tail.length > 0 ? [rest] : []), numbers].join(' ')}
        aria-describedby={detail.text ? about : undefined}
        {...hint}
        onClick={onToggle}
      >
        <span id={mark} className={styles.icon} data-tone={tone}>
          {icon}
        </span>
        <span
          id={words}
          className={styles.title}
          data-fits=""
          data-find-skip={isSaidBelow ? '' : undefined}
        >
          {title}
        </span>
        {tail.length > 0 && (
          <span id={rest} className={styles.tail} data-fits="">
            {tail.map(({ join, text, isBad }) => (
              <Fragment key={text}>
                {join}
                <span data-bad={isBad || undefined}>{text}</span>
              </Fragment>
            ))}
          </span>
        )}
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
