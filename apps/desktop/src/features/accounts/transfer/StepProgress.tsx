import { Check } from 'lucide-react';
import { type CSSProperties, type ReactNode, useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { announce } from '@/ui/LiveRegion';
import { ProgressBar } from '@/ui/ProgressBar';
import { Spinner } from '@/ui/Spinner';
import styles from './StepProgress.module.css';

const STATUS = {
  done: 'boot.stepDone',
  current: 'boot.stepCurrent',
  pending: 'boot.stepPending',
} as const;

export interface ProgressStep {
  id: string;
  label: string;
  /** Has no size to measure, such as a switch: no room is kept for its bar. */
  isUnmeasured?: boolean;
}

export interface StepProgressProps {
  /** What the work is about, above the steps: the file written, or where a sandbox goes. */
  icon: ReactNode;
  subject: string;
  /** The list's name for screen readers. */
  label: string;
  steps: ProgressStep[];
  /** The step that runs. */
  current: string;
  /** Bytes of that step; `total` is 0 while its size is unknown. */
  done: number;
  total: number;
  /** How far it is, in words: `12.1 GB / 23.4 GB`. */
  amount: string;
  /** Seconds left in the step, once its pace has settled. */
  remaining: number | null;
  /** What the step waits for, in place of its bar while its size is unknown. */
  caption?: string;
  /**
   * The most steps this work can list. Their room is kept from the start, so steps named later
   * never push the sheet's buttons down.
   */
  room?: number;
}

/**
 * Long work step by step: what is done, the step that runs with its bytes and, once its pace has
 * settled, the time it still needs, and what follows. The list never changes height while it
 * runs, so the button below it stays where the pointer is; and a step whose size is still to
 * come has the bar's room already, so what follows it stays too.
 */
export function StepProgress({
  icon,
  subject,
  label,
  steps,
  current,
  done,
  total,
  amount,
  remaining,
  caption,
  room = 0,
}: StepProgressProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const position = Math.max(
    0,
    steps.findIndex((step) => step.id === current),
  );
  const spoken = caption ?? steps[position]?.label ?? '';
  useEffect(() => announce(spoken), [spoken]);
  const measured = total > 0;
  const value = Math.min(done, total);
  return (
    <div className={styles.progress}>
      <p className={styles.subject}>
        {icon}
        <span className={styles.subjectName} title={subject}>
          {subject}
        </span>
      </p>
      <ol
        className={styles.steps}
        aria-label={label}
        style={{ '--room': Math.max(room, steps.length) } as CSSProperties}
      >
        {steps.map((step, index) => {
          const status = index < position ? 'done' : index === position ? 'current' : 'pending';
          return (
            <li
              key={step.id}
              className={styles.step}
              data-status={status}
              aria-label={t(STATUS[status], { step: step.label })}
            >
              <span className={styles.marker} aria-hidden="true">
                {status === 'done' ? (
                  <Check />
                ) : status === 'current' ? (
                  measured ? (
                    <span className={styles.dot} />
                  ) : (
                    <Spinner size="small" />
                  )
                ) : (
                  <span className={styles.pending} />
                )}
              </span>
              <span className={styles.label} aria-hidden="true">
                {step.label}
              </span>
              {status === 'current' && !measured && (caption || !step.isUnmeasured) && (
                <div className={styles.measure} data-idle aria-hidden="true">
                  {caption && <span className={styles.caption}>{caption}</span>}
                </div>
              )}
              {status === 'current' && measured && (
                <div className={styles.measure}>
                  <ProgressBar
                    aria-label={step.label}
                    valueLabel={amount}
                    value={value}
                    maxValue={total}
                  />
                  <p className={styles.meta}>
                    <span>{amount}</span>
                    {remaining !== null && (
                      <span className={styles.remaining}>{format.eta(remaining)}</span>
                    )}
                  </p>
                </div>
              )}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
