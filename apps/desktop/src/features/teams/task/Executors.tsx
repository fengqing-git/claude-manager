import { useTranslation } from 'react-i18next';
import type { TeamHandoffView, TeamJob } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { MemberFace } from '../people/MemberFace';
import { causeWord, useWhen } from '../words';
import styles from './Executors.module.css';

type Executor = TeamHandoffView['executors'][number];

const keyOf = (executor: Executor) => `${executor.from}-${executor.worker.name}`;

/**
 * 執行者: every member that worked on the task, why each left, and who would take it next.
 * While the pack is read for the first time, a task someone took shows the well's shape.
 */
export function Executors({
  view,
  job,
  isReading = false,
}: {
  view: TeamHandoffView | undefined;
  job: TeamJob;
  isReading?: boolean;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const format = useFormat();
  const executors = view?.executors;
  const motion = useListMotion(executors, keyOf);
  const wasTaken = Boolean(job.helper || job.agent) || (job.place?.handovers ?? 0) > 0;
  if (isReading) {
    if (!wasTaken) return null;
    return (
      <section className={styles.executors} aria-label={t('teams.task.executors')} aria-busy>
        <h3 className={styles.cap}>{t('teams.task.executors')}</h3>
        <div className={styles.skeleton} aria-hidden="true">
          <span className={styles.skelFace} />
          <span className={styles.skelLines}>
            <span className={styles.skelLine} style={{ width: 84 }} />
            <span className={styles.skelLine} data-quiet="" style={{ width: 56 }} />
          </span>
        </div>
      </section>
    );
  }
  if (motion.entries.length === 0 && !view?.next) return null;
  const last = (executors?.length ?? 0) - 1;
  return (
    <section className={styles.executors} aria-label={t('teams.task.executors')}>
      <h3 className={styles.cap}>{t('teams.task.executors')}</h3>
      <ol className={styles.chain} {...motion.listProps}>
        {motion.entries.map((entry) => {
          const executor = entry.item;
          const index = executors?.indexOf(executor) ?? -1;
          const isCurrent = executor.to === undefined && index === last;
          const steps = executor.steps ?? [];
          const span = executor.to
            ? t('teams.task.span', { from: when.clock(executor.from), to: when.clock(executor.to) })
            : t('teams.task.since', { from: when.clock(executor.from) });
          const detail =
            steps.length > 0
              ? t('teams.task.steps', { span, steps: format.list(steps.map(String)) })
              : span;
          return (
            <li key={entry.key} className={styles.link} {...motion.rowProps(entry)}>
              <div
                className={styles.executor}
                data-current={isCurrent || undefined}
                data-past={!isCurrent || undefined}
              >
                <MemberFace
                  worker={executor.worker.worker}
                  name={executor.worker.name}
                  size="large"
                  isFaint={!isCurrent && executor.to !== undefined}
                />
                <div className={styles.executorText}>
                  <span className={styles.executorName}>{executor.worker.name}</span>
                  <span className={styles.executorMeta}>{detail}</span>
                </div>
              </div>
              {executor.leftBecause && (
                <div className={styles.handover}>
                  <span className={styles.handoverCause}>{causeWord(executor.leftBecause, t)}</span>
                  <span className={styles.handoverRule} aria-hidden="true" />
                  <span className={styles.handoverHow}>
                    {executor.contextKept
                      ? executor.handoverMs !== undefined
                        ? t('teams.task.keptIn', {
                            seconds: format.number(Math.round(executor.handoverMs / 100) / 10),
                          })
                        : t('teams.task.kept')
                      : t('teams.task.fresh')}
                  </span>
                </div>
              )}
            </li>
          );
        })}
      </ol>
      {view?.next && job.state !== 'done' && (
        <span className={styles.next}>{t('teams.task.next', { name: view.next.name })}</span>
      )}
    </section>
  );
}
