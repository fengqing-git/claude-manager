import { CircleCheck, CircleX, GitMerge, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import type { TeamActivity } from '@/ipc/types';
import styles from '../chat/EventLine.module.css';
import { useWhen } from '../words';
import { namedTask } from './integrationWords';

/**
 * A line set into a goal's conversation, as its lead changes are: one of its merges stopped
 * (「「多視窗的 IPC 通道」合併時衝突，Claude Manager 派人處理」), its final checks ran, or the
 * person landed its branch.
 */
export function FlowLine({ entry, isNew = false }: { entry: TeamActivity; isNew?: boolean }) {
  const { t } = useTranslation();
  const when = useWhen();
  const { data: jobs } = useTeamJobs();
  const time = when.clock(entry.at);
  const titleOf = (id: string) => jobs?.find((job) => job.id === id)?.title;
  const { what } = entry;
  let text = '';
  let icon = <GitMerge className={styles.icon} size={14} strokeWidth={1.7} aria-hidden="true" />;
  switch (what.kind) {
    case 'mergeStopped':
      text = t(`teamsIntegration.activity.line.${what.cause}`, {
        title: namedTask(entry.job, titleOf, t),
        time,
      });
      icon = (
        <TriangleAlert className={styles.icon} size={14} strokeWidth={1.7} aria-hidden="true" />
      );
      break;
    case 'finalChecked':
      text = t(
        what.passed
          ? 'teamsIntegration.activity.line.finalPassed'
          : 'teamsIntegration.activity.line.finalFailed',
        { time },
      );
      icon = what.passed ? (
        <CircleCheck className={styles.icon} size={14} strokeWidth={1.7} aria-hidden="true" />
      ) : (
        <CircleX className={styles.icon} size={14} strokeWidth={1.7} aria-hidden="true" />
      );
      break;
    case 'landed':
      text = t('teamsIntegration.activity.line.landed', { into: what.into, time });
      break;
    default:
      return null;
  }
  return (
    <div
      className={styles.line}
      data-kind="flow"
      data-lead-event
      data-arrived={isNew || undefined}
      role="note"
    >
      <span className={styles.text}>
        {icon}
        {text}
      </span>
    </div>
  );
}
