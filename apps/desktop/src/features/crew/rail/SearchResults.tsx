import { useId, useMemo } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewClosedTasks } from '@/ipc/crewQueries';
import type { CrewTask } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat } from '@/lib/useFormat';
import { LoadProblem } from '../ui/LoadProblem';
import { ClosedRows } from './ClosedRows';
import { RailTaskRow, type RowSetting } from './RailTaskRow';
import styles from './SearchResults.module.css';

/** What a search found: open tasks as the rail shows them, then what is closed, a page at a time. */
export function SearchResults({
  found,
  text,
  isPending,
  setting,
}: {
  /** The open tasks that match. */
  found: readonly CrewTask[];
  /** The words the daemon was asked for. */
  text: string;
  isPending: boolean;
  setting: RowSetting;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const openId = useId();
  const closedId = useId();
  const { project, openTask, onOpen } = setting;
  const { data, error, refetch, hasNextPage, fetchNextPage, isFetchingNextPage, isFetching } =
    useCrewClosedTasks({ project: project.id, text: text || undefined }, text !== '');
  const closed = useMemo(
    () => (text === '' ? [] : data?.pages.flatMap((page) => page.tasks)),
    [data, text],
  );
  const motion = useListMotion(found, (task) => task.id);
  const total = text === '' ? 0 : (data?.pages[0]?.total ?? closed?.length ?? 0);
  const isDone = !isPending && !isFetching;
  const count = found.length + total;
  return (
    <div className={styles.results}>
      <p className="visually-hidden" role="status">
        {isDone ? t('crewRail.search.found', { count }) : ''}
      </p>
      {found.length > 0 && (
        <section aria-labelledby={openId}>
          <h3 id={openId} className={styles.heading}>
            {t('crewRail.search.unfinished')}
            <span className={styles.count}>{format.number(found.length)}</span>
          </h3>
          <ul className={styles.list} {...motion.listProps}>
            {motion.entries.map((entry) => (
              <li key={entry.key} {...motion.rowProps(entry)}>
                <RailTaskRow task={entry.item} setting={setting} />
              </li>
            ))}
          </ul>
        </section>
      )}
      {error && !data ? (
        <LoadProblem
          error={error}
          title={t('crew.rail.loadFailed')}
          onRetry={() => void refetch()}
          isCompact
        />
      ) : (
        total > 0 && (
          <section aria-labelledby={closedId}>
            <h3 id={closedId} className={styles.heading}>
              {t('crewRail.groups.done')}
              <span className={styles.count}>{format.number(total)}</span>
            </h3>
            <ClosedRows project={project} tasks={closed} openTask={openTask} onOpen={onOpen} />
            {hasNextPage && (
              <Button
                className={styles.more}
                isPending={isFetchingNextPage}
                onPress={() => void fetchNextPage()}
              >
                {t('crew.rail.moreClosed')}
              </Button>
            )}
          </section>
        )
      )}
      {isDone && count === 0 && <p className={styles.none}>{t('crew.rail.noMatch')}</p>}
    </div>
  );
}
