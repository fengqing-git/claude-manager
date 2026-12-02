import { Check } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import styles from './StartupPanel.module.css';

export type StepStatus = 'done' | 'current' | 'pending';

export interface StartupStep {
  id: string;
  label: string;
  status: StepStatus;
  /** After the label while the step runs, such as the proxy's name. */
  detail?: ReactNode;
  /** Under the label while the step runs, such as a progress bar. */
  extra?: ReactNode;
}

/** Steps before `current` are done, the one at it runs, the rest wait. */
export function stepStatus(index: number, current: number): StepStatus {
  if (index < current) return 'done';
  return index === current ? 'current' : 'pending';
}

const ACCESSIBLE_STATUS = {
  done: 'boot.stepDone',
  current: 'boot.stepCurrent',
  pending: 'boot.stepPending',
} as const;

interface StartupPanelProps {
  title: string;
  /** A quiet line under the title, such as how long it takes. */
  meta?: ReactNode;
  steps: readonly StartupStep[];
  /** The step list's accessible name. */
  stepsLabel: string;
  /** Notes and actions under the steps. */
  children?: ReactNode;
}

/**
 * A step's extra, open while it has one. It opens and folds by height rather than jumping,
 * and keeps showing what it last showed while it folds.
 */
function StepExtra({ content }: { content: ReactNode }) {
  const isOpen = Boolean(content);
  const [shown, setShown] = useState<ReactNode>(content);
  if (isOpen && content !== shown) setShown(content);
  return (
    <div
      className={styles.extra}
      data-open={isOpen || undefined}
      inert={!isOpen}
      aria-hidden={isOpen ? undefined : true}
    >
      <div className={styles.extraBody}>
        <div className={styles.extraContent}>{isOpen ? content : shown}</div>
      </div>
    </div>
  );
}

/** Steps one under the other: done ones checked, the current one at work, the rest to come. */
export function StartupSteps({ steps, label }: { steps: readonly StartupStep[]; label: string }) {
  const { t } = useTranslation();
  return (
    <ol className={styles.steps} aria-label={label}>
      {steps.map((step) => (
        <li
          key={step.id}
          className={styles.step}
          data-status={step.status}
          aria-label={t(ACCESSIBLE_STATUS[step.status], { step: step.label })}
        >
          <span className={styles.marker} aria-hidden="true">
            {step.status === 'done' ? (
              <Check />
            ) : step.status === 'current' ? (
              <Spinner size="small" />
            ) : (
              <span className={styles.pending} />
            )}
          </span>
          <span className={styles.text} aria-hidden="true">
            <span className={styles.label}>{step.label}</span>
            {step.status === 'current' && step.detail && (
              <span className={styles.detail}>{step.detail}</span>
            )}
          </span>
          <StepExtra content={step.status === 'current' ? step.extra : undefined} />
        </li>
      ))}
    </ol>
  );
}

/** An account getting ready, step by step: the layout booting and first-time setup share. */
export function StartupPanel({ title, meta, steps, stepsLabel, children }: StartupPanelProps) {
  return (
    <div className={styles.panel}>
      <div className={styles.header}>
        <h2 className={styles.title}>{title}</h2>
        {meta && <p className={styles.meta}>{meta}</p>}
      </div>
      <StartupSteps steps={steps} label={stepsLabel} />
      {children}
    </div>
  );
}
