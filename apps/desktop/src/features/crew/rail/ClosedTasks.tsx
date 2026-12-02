import { ChevronRight, Search, X } from 'lucide-react';
import { useEffect, useId, useMemo, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewClosedTasks } from '@/ipc/crewQueries';
import type { CrewProject } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import { taskLine } from '../model/taskWords';
import { OldWorktreesLine } from '../old/OldWorktreesLine';
import { LoadProblem } from '../ui/LoadProblem';
import { useWordContext } from '../useWordContext';
import styles from './ClosedTasks.module.css';
import { TaskRow } from './TaskRow';
import { useTaskTime } from './useTaskTime';

const SEARCH_AFTER_MS = 250;

/** `text` once typing has paused. */
function useSettled(text: string): string {
  const [settled, setSettled] = useState(text);
  useEffect(() => {
    if (text === '') {
      setSettled('');
      return;
    }
    const timer = window.setTimeout(() => setSettled(text), SEARCH_AFTER_MS);
    return () => window.clearTimeout(timer);
  }, [text]);
  return settled;
}

/** Whether 完成 is open, by project, while the app runs. */
const opened = new Set<string>();

/** What is closed: folded away until asked for, then searched and read a page at a time. */
export function ClosedTasks({
  project,
  goal,
  member,
  count,
  openTask,
  onOpen,
}: {
  project: CrewProject;
  goal: string | null;
  member: string | null;
  /** How many of the goal's are closed; null for the whole project's, which the list tells. */
  count: number | null;
  openTask: string | undefined;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const timeOf = useTaskTime();
  const context = useWordContext(project);
  const panel = useId();
  const [isOpen, setIsOpen] = useState(() => opened.has(project.id));
  const [search, setSearch] = useState('');
  const text = useSettled(search.trim());
  const { data, error, refetch, hasNextPage, fetchNextPage, isFetchingNextPage, isFetching } =
    useCrewClosedTasks(
      { project: project.id, goal: goal ?? undefined, text: text || undefined },
      isOpen || goal === null,
    );
  const tasks = useMemo(
    () =>
      (data?.pages ?? [])
        .flatMap((page) => page.tasks)
        .filter((task) => member === null || task.member === member),
    [data, member],
  );
  const motion = useListMotion(data ? tasks : undefined, (task) => task.id);
  const total = text === '' ? (data?.pages[0]?.total ?? count ?? 0) : (count ?? tasks.length);
  const toggle = () => {
    if (isOpen) opened.delete(project.id);
    else opened.add(project.id);
    setIsOpen(!isOpen);
  };
  if (total === 0 && search === '') return null;
  return (
    <section className={styles.closed} aria-label={t('crew.rail.groups.done')}>
      <h3 className={styles.headLine}>
        <button
          type="button"
          className={styles.head}
          aria-expanded={isOpen}
          aria-controls={panel}
          onClick={toggle}
        >
          {t('crew.rail.groups.done')}
          <span className={styles.count}>{format.number(total)}</span>
          <ChevronRight
            className={styles.chevron}
            data-open={isOpen || undefined}
            aria-hidden="true"
          />
        </button>
      </h3>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          {isOpen && <OldWorktreesLine project={project.id} />}
          <div className={styles.search}>
            <Search className={styles.searchIcon} aria-hidden="true" />
            <input
              className={styles.field}
              type="text"
              value={search}
              placeholder={t('crew.rail.search')}
              aria-label={t('crew.rail.search')}
              spellCheck={false}
              autoComplete="off"
              onChange={(event) => setSearch(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== 'Escape' || search === '') return;
                event.stopPropagation();
                setSearch('');
              }}
            />
            {search !== '' && (
              <Button
                className={styles.clear}
                aria-label={t('crew.rail.clearSearch')}
                onPress={() => setSearch('')}
              >
                <X aria-hidden="true" />
              </Button>
            )}
          </div>
          {error && !data ? (
            <LoadProblem
              error={error}
              title={t('crew.rail.loadFailed')}
              onRetry={() => void refetch()}
              isCompact
            />
          ) : (
            <ul className={styles.list} {...motion.listProps}>
              {motion.entries.map((entry) => {
                const task = entry.item;
                const { text: line, tone } = taskLine(task, context, t);
                return (
                  <li key={entry.key} {...motion.rowProps(entry)}>
                    <TaskRow
                      project={project.id}
                      task={task}
                      member={context.memberOf(task.member)}
                      line={line}
                      tone={tone}
                      time={timeOf(task, now)}
                      isOpen={task.id === openTask}
                      onOpen={onOpen}
                    />
                  </li>
                );
              })}
            </ul>
          )}
          {data && tasks.length === 0 && !isFetching && (
            <p className={styles.none}>{t('crew.rail.noMatch')}</p>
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
