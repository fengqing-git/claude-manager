import { useTranslation } from 'react-i18next';
import { useTeamIntegrations } from '@/ipc/teamsQueries';
import type { Team, TeamJob, TeamMergeItem } from '@/ipc/types';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import { FileList } from './FileList';
import styles from './FlowBlock.module.css';
import { namedTask } from './integrationWords';
import { MERGE_TONE, MergeIcon } from './MergeMark';
import { RetryMerge } from './RetryMerge';
import { TaskLink } from './TaskLink';

/**
 * The task's merge into its goal's integration branch: where it stands, the files that did
 * not merge, the integration task resolving it, and 再合併一次 once it stopped.
 */
export function MergeSection({
  job,
  team,
  item,
  titleOf,
}: {
  job: TeamJob;
  team: Team;
  item: TeamMergeItem;
  titleOf: (id: string) => string | undefined;
}) {
  const { t } = useTranslation();
  const when = useWhen();
  const go = useTeamsNav();
  const { data: integrations } = useTeamIntegrations(team.id);
  const branch =
    integrations?.find((one) => one.items.some((entry) => entry.job === job.id))?.branch ??
    `cm/goal/${job.place?.goal ?? ''}`;
  const isStopped = item.state === 'conflict' || item.state === 'check_failed';
  const sentence =
    item.state === 'merged'
      ? t('teamsIntegration.detail.merge.merged', { branch, time: when.clock(item.at) })
      : item.state === 'conflict'
        ? t('teamsIntegration.detail.merge.conflict', {
            branch,
            count: item.conflictFiles?.length ?? 0,
          })
        : t(`teamsIntegration.detail.merge.${item.state}`, { branch });
  return (
    <div className={styles.section}>
      <span className={styles.icon} data-tone={MERGE_TONE[item.state]}>
        <MergeIcon state={item.state} />
      </span>
      <div className={styles.body}>
        <p className={styles.line}>{sentence}</p>
        {item.conflictFiles && item.conflictFiles.length > 0 && (
          <FileList files={item.conflictFiles} />
        )}
        {item.state === 'failed' && item.note && <p className={styles.note}>{item.note}</p>}
        {isStopped && (item.rounds ?? 0) > 1 && (
          <p className={styles.sub}>
            {t('teamsIntegration.detail.merge.rounds', { count: item.rounds })}
          </p>
        )}
        {isStopped &&
          (item.integrationJob ? (
            <TaskLink
              job={item.integrationJob}
              title={titleOf(item.integrationJob)}
              label={t('teamsIntegration.detail.merge.fixBy', {
                title: namedTask(item.integrationJob, titleOf, t),
              })}
              onOpen={() => go({ job: item.integrationJob }, { push: true })}
            />
          ) : (
            <p className={styles.sub}>{t('teamsIntegration.detail.merge.noFix')}</p>
          ))}
        <span className={styles.actions}>
          <RetryMerge item={item} title={job.title} />
        </span>
      </div>
    </div>
  );
}
