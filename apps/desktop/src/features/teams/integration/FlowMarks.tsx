import type { TFunction } from 'i18next';
import { ChevronsUp, GitMerge, ScanSearch } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { taskName } from '@/features/team/orders/taskTitle';
import { useTeamJobs } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { type FlowMark, flowMarks } from './flowModel';
import styles from './Marks.module.css';
import { MergeMark } from './MergeMark';

/**
 * A card's marks for phase 2: 整合「…」 or 審查「…」 on Claude Manager's own tasks, the merge,
 * the cross review before it, and an escalation. Plain text, so a card's button can point its
 * description at them (`id`).
 */
export function FlowMarks({
  job,
  id,
  className,
}: {
  job: TeamJob;
  id?: string;
  className?: string;
}) {
  const { t } = useTranslation();
  const marks = flowMarks(job);
  if (marks.length === 0) return null;
  return (
    <span id={id} className={classNames(styles.marks, className)}>
      {marks.map((mark) =>
        mark.kind === 'integrates' || mark.kind === 'reviews' ? (
          <LinkMark key={mark.kind} mark={mark} />
        ) : (
          <Mark key={mark.kind} mark={mark} titleOf={() => undefined} t={t} />
        ),
      )}
    </span>
  );
}

/** What Claude Manager's own task resolves or reviews, by that task's title. */
function LinkMark({ mark }: { mark: Extract<FlowMark, { kind: 'integrates' | 'reviews' }> }) {
  const { t } = useTranslation();
  // Only these few cards follow the task list, for the one title they name.
  const { data: jobs } = useTeamJobs();
  const titleOf = (id: string) => jobs?.find((one) => one.id === id)?.title;
  return <Mark mark={mark} titleOf={titleOf} t={t} />;
}

function Mark({
  mark,
  titleOf,
  t,
}: {
  mark: FlowMark;
  titleOf: (id: string) => string | undefined;
  t: TFunction;
}) {
  if (mark.kind === 'merge') return <MergeMark item={mark.item} />;
  const words = flowMarkWord(mark, titleOf, t);
  const tone =
    mark.kind === 'review'
      ? mark.isOpen
        ? 'live'
        : mark.verdict === 'pass'
          ? 'ok'
          : 'warn'
      : mark.kind === 'escalation'
        ? mark.level >= 3
          ? 'danger'
          : 'warn'
        : 'live';
  const icon =
    mark.kind === 'escalation' ? (
      <ChevronsUp aria-hidden="true" />
    ) : mark.kind === 'integrates' ? (
      <GitMerge aria-hidden="true" />
    ) : (
      <ScanSearch aria-hidden="true" />
    );
  return (
    <span className={styles.mark} data-tone={tone} title={words}>
      {icon}
      <span className={styles.markText}>{words}</span>
    </span>
  );
}

/** A mark in words, for its capsule and the card's spoken label. */
export function flowMarkWord(
  mark: FlowMark,
  titleOf: (id: string) => string | undefined,
  t: TFunction,
): string {
  const named = (id: string) => {
    const title = titleOf(id);
    return title === undefined ? t('teamsIntegration.someTask') : taskName(t, title);
  };
  switch (mark.kind) {
    case 'integrates':
      return t('teamsIntegration.mark.integrates', { title: named(mark.job) });
    case 'reviews':
      return t('teamsIntegration.mark.reviews', { title: named(mark.job) });
    case 'merge':
      return mark.item.state === 'conflict'
        ? t('teamsIntegration.mark.conflict', { count: mark.item.conflictFiles?.length ?? 0 })
        : t(`teamsIntegration.mark.${mark.item.state}`);
    case 'review':
      if (mark.isOpen) return t('teamsIntegration.mark.reviewOpen', { round: mark.round });
      return mark.verdict === 'pass'
        ? t('teamsIntegration.mark.reviewPass')
        : t('teamsIntegration.mark.reviewChanges', { round: mark.round });
    case 'escalation':
      return t('teamsIntegration.mark.escalated', { level: mark.level });
  }
}
