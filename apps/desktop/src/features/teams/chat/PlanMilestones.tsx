import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { type ListMotionRowProps, useListMotion } from '@/lib/motion/useListMotion';
import styles from './PlanMilestones.module.css';
import { type PlanRowContext, PlanRows } from './PlanRow';
import type { PlanGroup } from './planRows';

/** A plan by milestone (里程碑), in the order its flow reaches each, 其他 last. */
export function PlanMilestones({
  groups,
  context,
}: {
  groups: readonly PlanGroup[];
  context: PlanRowContext;
}) {
  // Milestones the plan gains open into place, as tasks do within each.
  const motion = useListMotion(groups, (group) => group.key);
  return (
    <ol className={styles.groups} {...motion.listProps}>
      {motion.entries.map((entry) => (
        <Milestone
          key={entry.key}
          group={entry.item}
          context={context}
          rowProps={motion.rowProps(entry)}
        />
      ))}
    </ol>
  );
}

/** One milestone: a quiet head with how much of it is accepted, then its tasks. */
function Milestone({
  group,
  context,
  rowProps,
}: {
  group: PlanGroup;
  context: PlanRowContext;
  rowProps: ListMotionRowProps;
}) {
  const { t } = useTranslation();
  const nameId = useId();
  const countId = useId();
  const name = group.name ?? t('teamsDispatch.plan.milestoneOther');
  // A refused call made no tasks: nothing of it can be done.
  const hasCount = group.total > 0 && !context.isRefused;
  const isDone = hasCount && group.done === group.total;
  return (
    <li className={styles.group} {...rowProps}>
      <div className={styles.groupHead}>
        <span
          className={styles.milestone}
          data-kind={group.name === null ? 'other' : 'named'}
          data-done={isDone || undefined}
          aria-hidden="true"
        />
        <h4 id={nameId} className={styles.groupName} title={name}>
          {name}
        </h4>
        {hasCount && (
          <span id={countId} className={styles.groupCount}>
            {t('teamsDispatch.plan.milestoneDone', { done: group.done, total: group.total })}
          </span>
        )}
      </div>
      <PlanRows
        rows={group.tasks}
        context={context}
        labelledBy={hasCount ? `${nameId} ${countId}` : nameId}
      />
    </li>
  );
}
