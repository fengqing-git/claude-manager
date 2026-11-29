import { useTranslation } from 'react-i18next';
import type { TeamJob } from '@/ipc/types';
import { JobStateChip } from '../board/JobStateChip';
import { isAskingYou } from '../model/teamJobs';
import { useWhen } from '../words';
import conversation from './Conversation.module.css';
import styles from './LegacyRecords.module.css';

/**
 * 舊紀錄: the tasks from before teams that this team took in, read-only once they end; the ones
 * stopped on a question for the owner come first.
 */
export function LegacyRecords({
  jobs,
  onOpen,
}: {
  jobs: readonly TeamJob[];
  onOpen: (job: string) => void;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const ordered = [...jobs.filter(isAskingYou), ...jobs.filter((job) => !isAskingYou(job))];
  return (
    <section className={conversation.panel} aria-label={t('teams.legacy.title')}>
      <div className={conversation.head}>
        <h2 className={conversation.title}>{t('teams.legacy.title')}</h2>
        <span className={conversation.leadLine} title={t('teams.legacy.body')}>
          <span className={conversation.leadPart}>{t('teams.legacy.body')}</span>
        </span>
      </div>
      <ul className={styles.list}>
        {ordered.map((job) => (
          <li key={job.id}>
            <button type="button" className={styles.row} onClick={() => onOpen(job.id)}>
              <span className={styles.title}>{job.title}</span>
              <span className={styles.meta}>
                {job.helperName} · {when.clock(job.updatedAt)}
              </span>
              <JobStateChip job={job} />
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
