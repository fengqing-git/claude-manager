import type { TFunction } from 'i18next';
import { ChevronsUp, GitMerge, ScanSearch } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { taskName } from '@/features/team/orders/taskTitle';
import { useTeamJobs } from '@/ipc/queries';
import type { Team, TeamHistoryEntry, TeamJob } from '@/ipc/types';
import { jobWorkerKey, workerKey } from '../model/workers';
import { useTeamsNav } from '../useTeamsNav';
import styles from './FlowBlock.module.css';
import { hasFlow, latestReview } from './flowModel';
import { MergeSection } from './MergeSection';
import { ReviewSection } from './ReviewSection';
import { TaskLink } from './TaskLink';

/**
 * 合併與審查, in a task's detail: what Claude Manager's own task resolves or reviews, where the
 * task's merge stands (and 再合併一次 when it stopped), its cross review with the findings, and
 * its escalation. Nothing for a task none of this touched.
 */
export function FlowBlock({
  job,
  team,
  history,
}: {
  job: TeamJob;
  team: Team;
  history: readonly TeamHistoryEntry[] | undefined;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const { data: jobs } = useTeamJobs();
  if (!hasFlow(job, history)) return null;
  const titleOf = (id: string) => jobs?.find((one) => one.id === id)?.title;
  const place = job.place;
  const escalation = place?.escalation;
  return (
    <section className={styles.block} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {t('teamsIntegration.detail.title')}
      </h3>
      {place?.integrates && (
        <LinkLine
          icon={<GitMerge aria-hidden="true" />}
          text={t(`teamsIntegration.detail.integrates.${place.integrates.cause}`, {
            title: named(place.integrates.job, titleOf, t),
          })}
          sub={
            place.integrates.round > 1
              ? t('teamsIntegration.detail.integrates.round', { round: place.integrates.round })
              : null
          }
          job={place.integrates.job}
          title={titleOf(place.integrates.job)}
        />
      )}
      {place?.reviews && (
        <LinkLine
          icon={<ScanSearch aria-hidden="true" />}
          text={t('teamsIntegration.detail.reviews', {
            title: named(place.reviews.job, titleOf, t),
            round: place.reviews.round,
          })}
          sub={null}
          job={place.reviews.job}
          title={titleOf(place.reviews.job)}
        />
      )}
      {place?.merge && <MergeSection job={job} team={team} item={place.merge} titleOf={titleOf} />}
      {(place?.review || latestReview(history)) && (
        <ReviewSection review={place?.review} entry={latestReview(history)} />
      )}
      {escalation && escalation.level >= 2 && (
        <div className={styles.section}>
          <span className={styles.icon} data-tone={escalation.level >= 3 ? 'danger' : 'warn'}>
            <ChevronsUp aria-hidden="true" />
          </span>
          <div className={styles.body}>
            <p className={styles.line}>{escalationWords(job, t)}</p>
            {escalation.level < 3 && escalation.rejections > 0 && (
              <p className={styles.sub}>
                {t('teamsIntegration.detail.escalation.rejections', {
                  count: escalation.rejections,
                })}
              </p>
            )}
          </div>
        </div>
      )}
    </section>
  );
}

/**
 * The escalation in a sentence. Level 2 names who it moved away from only when it says, and who
 * has it only once that is someone else: until the next member starts, the task still carries
 * the old one's name. Level 3 never counts members (a role of one escalates too).
 */
export function escalationWords(job: TeamJob, t: TFunction): string {
  const escalation = job.place?.escalation;
  if (!escalation) return '';
  if (escalation.level >= 3) return t('teamsIntegration.detail.escalation.level3');
  const from = escalation.from;
  if (!from) return t('teamsIntegration.detail.escalation.level2Plain');
  const holder = jobWorkerKey(job);
  return holder && holder !== workerKey(from.worker) && job.helperName
    ? t('teamsIntegration.detail.escalation.level2', { from: from.name, to: job.helperName })
    : t('teamsIntegration.detail.escalation.level2Next', { from: from.name });
}

function named(id: string, titleOf: (id: string) => string | undefined, t: TFunction) {
  const title = titleOf(id);
  return title === undefined ? t('teamsIntegration.someTask') : taskName(t, title);
}

/** What Claude Manager's own task is for, with the task it serves one press away. */
function LinkLine({
  icon,
  text,
  sub,
  job,
  title,
}: {
  icon: React.ReactNode;
  text: string;
  sub: string | null;
  job: string;
  title: string | undefined;
}) {
  const go = useTeamsNav();
  return (
    <div className={styles.section}>
      <span className={styles.icon} data-tone="live">
        {icon}
      </span>
      <div className={styles.body}>
        <p className={styles.line}>{text}</p>
        {sub && <p className={styles.sub}>{sub}</p>}
        <TaskLink job={job} title={title} onOpen={() => go({ job }, { push: true })} />
      </div>
    </div>
  );
}
