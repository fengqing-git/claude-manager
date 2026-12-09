import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewJobs } from '@/ipc/crewOpsQueries';
import { useCrewGoals } from '@/ipc/crewQueries';
import type { CrewJob } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { Spinner } from '@/ui/Spinner';
import { useTaskNames } from '../machines/useTaskNames';
import { LoadProblem } from '../ui/LoadProblem';
import { JobRow } from './JobRow';
import styles from './Jobs.module.css';
import { sortJobs } from './jobModel';
import { StopJob } from './StopJob';

/** What 駕駛員 and members left running with `host`, and what of it has ended. */
export function JobList({
  project,
  onOpen,
}: {
  project: string;
  /** Opens a goal, and a task in it. */
  onOpen: (goal: string, task?: string) => void;
}) {
  const { t } = useTranslation();
  const now = useNow(10_000);
  const query = useCrewJobs(project);
  const goals = useCrewGoals(project);
  const jobs = query.data ? sortJobs(query.data) : undefined;
  const nameOf = useTaskNames(project, jobs?.map((job) => job.task) ?? []);
  const rows = useListMotion(jobs, (job) => job.id);
  const [stopping, setStopping] = useState<CrewJob | null>(null);
  const titleId = useId();
  const goalTitle = (id?: string) => goals.data?.find((goal) => goal.id === id)?.title;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {t('crewPanels.jobs.title')}
      </h3>
      {query.error && !query.data ? (
        <LoadProblem
          error={query.error}
          title={t('crewPanels.jobs.unread')}
          onRetry={() => void query.refetch()}
          isCompact
        />
      ) : !query.data ? (
        <div className={styles.loading}>
          <Spinner label={t('common.loading')} />
        </div>
      ) : rows.entries.length === 0 ? (
        <p className={styles.none}>{t('crewPanels.jobs.none')}</p>
      ) : (
        <ul className={styles.list} aria-labelledby={titleId} {...rows.listProps}>
          {rows.entries.map((entry) => {
            const job = entry.item;
            const task = nameOf(job.task);
            const goal = job.goal ?? task?.goal;
            return (
              <li key={entry.key} {...rows.rowProps(entry)}>
                <JobRow
                  job={job}
                  owner={job.task ? task?.title : goalTitle(goal)}
                  onOpenOwner={goal ? () => onOpen(goal, job.task) : undefined}
                  onStop={() => setStopping(job)}
                  now={now}
                />
              </li>
            );
          })}
        </ul>
      )}
      {stopping && <StopJob job={stopping} onClose={() => setStopping(null)} />}
    </section>
  );
}
