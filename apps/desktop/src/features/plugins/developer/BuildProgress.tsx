import { Check } from 'lucide-react';
import { useEffect, useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { DevBuild } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { announce } from '@/ui/LiveRegion';
import { Spinner } from '@/ui/Spinner';
import styles from './BuildProgress.module.css';
import { BUILD_STEPS } from './buildText';
import { useBuildTime } from './useBuildTime';

export interface BuildProgressProps {
  build: DevBuild;
  onCancel: () => void;
  isCancelling?: boolean;
}

/**
 * A build under way: the step it is at among check, fetch, build, pack and install, how long
 * each step took, the time so far and the tools' newest line. Each new step is announced; the
 * tools' lines are not, they come too fast.
 */
export function BuildProgress({ build, onCancel, isCancelling = false }: BuildProgressProps) {
  const { t } = useTranslation();
  const time = useBuildTime();
  const now = useNow(1000);
  const titleId = useId();
  const took = new Map(build.steps.map((step) => [step.step, step.millis]));
  const doing = t(`developer.build.doing.${build.step}`);
  const name = build.slug ?? baseName(build.folder);
  const elapsed = Math.max(0, now - Date.parse(build.startedAt));

  useEffect(() => announce(doing), [doing]);

  return (
    <section className={styles.progress} aria-labelledby={titleId} aria-busy="true">
      <div className={styles.head}>
        <div className={styles.headText}>
          <h3 id={titleId} className={styles.title}>
            {build.automatic
              ? t('developer.build.automatic')
              : t('developer.build.title', { name })}
          </h3>
          <p className={styles.status}>
            <span>{doing}</span>
            <span aria-hidden="true">·</span>
            <span className={styles.elapsed}>
              {t('developer.build.elapsed', { time: time(elapsed) })}
            </span>
          </p>
        </div>
        <Button size="small" isPending={isCancelling} onPress={onCancel}>
          {t('developer.build.cancel')}
        </Button>
      </div>
      <ol className={styles.steps} aria-label={t('developer.build.steps')}>
        {BUILD_STEPS.map((step) => {
          const millis = took.get(step);
          const state = millis !== undefined ? 'done' : step === build.step ? 'current' : 'pending';
          const label = t(`developer.build.step.${step}`);
          return (
            <li
              key={step}
              className={styles.step}
              data-state={state}
              aria-current={state === 'current' ? 'step' : undefined}
            >
              <span className={styles.mark} aria-hidden="true">
                {state === 'done' ? (
                  <Check />
                ) : state === 'current' ? (
                  <Spinner size="small" />
                ) : null}
              </span>
              <span className={styles.stepName} aria-hidden="true">
                {label}
              </span>
              <span className={styles.stepTime} aria-hidden="true">
                {millis !== undefined ? time(millis, true) : ' '}
              </span>
              <span className="visually-hidden">
                {millis !== undefined
                  ? t('developer.build.stepDone', { step: label, time: time(millis, true) })
                  : state === 'current'
                    ? t('developer.build.stepCurrent', { step: label })
                    : t('developer.build.stepPending', { step: label })}
              </span>
            </li>
          );
        })}
      </ol>
      {build.line && (
        <p className={styles.line} title={build.line}>
          <span className="visually-hidden">{t('developer.build.line')}</span>
          {build.line}
        </p>
      )}
    </section>
  );
}
