import { CircleX, GitMerge, GitPullRequestArrow, ShieldAlert, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamMergeItem, TeamMergeState } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import type { IntegrationTone } from './integrationModel';
import { mergeMarkWord } from './integrationWords';
import styles from './Marks.module.css';

export const MERGE_TONE: Readonly<Record<TeamMergeState, IntegrationTone>> = {
  queued: 'quiet',
  merging: 'live',
  checking: 'live',
  merged: 'ok',
  conflict: 'warn',
  check_failed: 'warn',
  failed: 'danger',
};

const ICONS: Readonly<Record<TeamMergeState, ReactNode>> = {
  queued: <GitPullRequestArrow aria-hidden="true" />,
  merging: <GitMerge aria-hidden="true" />,
  checking: <GitMerge aria-hidden="true" />,
  merged: <GitMerge aria-hidden="true" />,
  conflict: <TriangleAlert aria-hidden="true" />,
  check_failed: <ShieldAlert aria-hidden="true" />,
  failed: <CircleX aria-hidden="true" />,
};

/** A merge state's own icon. Decorative. */
export function MergeIcon({ state }: { state: TeamMergeState }) {
  return <>{ICONS[state]}</>;
}

/** Where a task stands in its goal's merge queue: 排隊合併, 合併中, 已合併, 衝突 2 個檔案… */
export function MergeMark({
  item,
  className,
}: {
  item: Pick<TeamMergeItem, 'state' | 'conflictFiles'>;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <span className={classNames(styles.mark, className)} data-tone={MERGE_TONE[item.state]}>
      {ICONS[item.state]}
      {mergeMarkWord(item, t)}
    </span>
  );
}
