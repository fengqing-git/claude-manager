import { useTranslation } from 'react-i18next';
import { classNames } from '@/ui/classNames';
import { stepIndex } from './flow';
import styles from './Stepper.module.css';
import type { OnboardingStep } from './stepIds';

/** Thin segments that fill as the flow advances, with the step named below. */
export function Stepper({
  step,
  steps,
  className,
}: {
  step: OnboardingStep;
  steps: readonly OnboardingStep[];
  className?: string;
}) {
  const { t } = useTranslation();
  const current = stepIndex(step, steps);
  const name = t(`onboarding.steps.${step}`);
  return (
    <div className={classNames(styles.stepper, className)} data-tauri-drag-region>
      <ol className={styles.segments} aria-hidden="true">
        {steps.map((id, index) => (
          <li
            key={id}
            className={styles.segment}
            data-state={index < current ? 'done' : index === current ? 'current' : 'next'}
          />
        ))}
      </ol>
      <p className={styles.label}>
        <span className="visually-hidden">
          {t('onboarding.progress', { current: current + 1, total: steps.length, name })}
        </span>
        <span key={step} className={styles.name} aria-hidden="true">
          {name}
        </span>
      </p>
    </div>
  );
}
