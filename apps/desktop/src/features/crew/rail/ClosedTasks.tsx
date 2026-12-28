import { useId, useMemo, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewClosedTasks, useCrewResultTasks } from '@/ipc/crewQueries';
import type { CrewProject, CrewTaskResult } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { OldWorktreesLine } from '../old/OldWorktreesLine';
import { LoadProblem } from '../ui/LoadProblem';
import { ClosedRows } from './ClosedRows';
import styles from './ClosedTasks.module.css';
import { GroupHead } from './GroupHead';
import { ResultChips } from './ResultChips';
import type { ResultCounts } from './results';

/** The key its folding is kept by, beside the other groups'. */
export const CLOSED_GROUP = 'status:done';

/**
 * What is closed: folded away until asked for, then read a page at a time. What the finished work
 * came to stays in sight under its heading, and lists only its own tasks once pressed.
 */
export function ClosedTasks({
  project,
  goal,
  member,
  count,
  results,
  isOpen,
  onToggle,
  openTask,
  onOpen,
}: {
  project: CrewProject;
  goal: string | null;
  member: string | null;
  /** How many of the goal's are closed; null for the whole project's, which the list tells. */
  count: number | null;
  results: ResultCounts;
  isOpen: boolean;
  onToggle: () => void;
  openTask: string | undefined;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const panel = useId();
  const [picked, setPicked] = useState<CrewTaskResult | null>(null);
  // One that has none left here lets go, as a member's chip does.
  const result = picked !== null && results[picked] > 0 ? picked : null;
  const scope = { project: project.id, goal: goal ?? undefined };
  const closed = useCrewClosedTasks(scope, isOpen || goal === null);
  const ofResult = useCrewResultTasks({ ...scope, result }, isOpen);
  const shown = result === null ? closed : ofResult;
  const { data, error, refetch, hasNextPage, fetchNextPage, isFetchingNextPage } = shown;
  // Asked for one result, the daemon lists the open ones too, which stand in their own groups.
  const tasks = useMemo(
    () =>
      data?.pages
        .flatMap((page) => page.tasks)
        .filter((task) => task.state === 'closed' && (member === null || task.member === member)),
    [data, member],
  );
  const total = closed.data?.pages[0]?.total ?? count ?? 0;
  if (total === 0) return null;
  const name = t('crewRail.groups.done');
  return (
    <section className={styles.closed} aria-label={name} data-group={CLOSED_GROUP}>
      <GroupHead
        id={CLOSED_GROUP}
        name={name}
        label={t('crewRail.group.label', { group: name, count: total })}
        count={format.number(total)}
        isOpen={isOpen}
        controls={panel}
        onToggle={onToggle}
      />
      <ResultChips
        counts={results}
        value={result}
        onChange={(next) => {
          setPicked(next);
          if (next !== null && !isOpen) onToggle();
        }}
      />
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          {isOpen && <OldWorktreesLine project={project.id} />}
          {error && !data ? (
            <LoadProblem
              error={error}
              title={t('crew.rail.loadFailed')}
              onRetry={() => void refetch()}
              isCompact
            />
          ) : (
            <ClosedRows project={project} tasks={tasks} openTask={openTask} onOpen={onOpen} />
          )}
          {result !== null && tasks?.length === 0 && !hasNextPage && (
            <p className={styles.none}>{t('crewRail.results.none')}</p>
          )}
          {hasNextPage && (
            <Button
              className={styles.more}
              isPending={isFetchingNextPage}
              onPress={() => void fetchNextPage()}
            >
              {t('crew.rail.moreClosed')}
            </Button>
          )}
        </Collapse>
      </div>
    </section>
  );
}
