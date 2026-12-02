import { ChevronRight } from 'lucide-react';
import { type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import { needsAuthorization } from '../model/engines';
import type { RailGroup, RailGroupId, RailRow } from '../model/rail';
import { taskLine, waitWords } from '../model/taskWords';
import { TaskFace } from '../people/TaskFace';
import { EngineFixButton } from '../ui/EngineFixButton';
import { useWordContext } from '../useWordContext';
import styles from './OpenTasks.module.css';
import { TaskRow } from './TaskRow';
import { useTaskTime } from './useTaskTime';

/** Rows a group draws at first, and adds each time more are asked for. */
export const GROUP_PAGE = 40;

const TONE: Readonly<Record<RailGroupId, string>> = {
  you: 'warn',
  working: 'live',
  lead: 'lead',
  waiting: 'quiet',
};

type Fold = Extract<RailRow, { kind: 'fold' }>;

/** What the one list holds: a group's heading, its rows, and the way to more of them. */
type Entry =
  | { kind: 'head'; key: string; group: RailGroupId; count: number }
  | { kind: 'task'; key: string; task: CrewTask; isNested: boolean }
  | { kind: 'fold'; key: string; fold: Fold; isOpen: boolean }
  | { kind: 'more'; key: string; group: RailGroupId; left: number };

export function entriesOf(
  groups: readonly RailGroup[],
  openFolds: ReadonlySet<string>,
  limits: Readonly<Partial<Record<RailGroupId, number>>>,
): Entry[] {
  return groups.flatMap((group): Entry[] => {
    const limit = limits[group.id] ?? GROUP_PAGE;
    const rows = group.rows.slice(0, limit);
    const left = group.rows.length - rows.length;
    return [
      { kind: 'head', key: `head:${group.id}`, group: group.id, count: group.count },
      ...rows.flatMap((row): Entry[] => {
        if (row.kind === 'task') {
          return [{ kind: 'task', key: row.key, task: row.task, isNested: false }];
        }
        const isOpen = openFolds.has(row.key);
        return [
          { kind: 'fold', key: row.key, fold: row, isOpen },
          ...(isOpen
            ? row.tasks.map((task): Entry => ({ kind: 'task', key: task.id, task, isNested: true }))
            : []),
        ];
      }),
      ...(left > 0
        ? [{ kind: 'more' as const, key: `more:${group.id}`, group: group.id, left }]
        : []),
    ];
  });
}

/**
 * Every open task in its group, as one list: a task that moves to another group slides there
 * instead of going here and coming there. Tasks that wait for the same thing share a row, which
 * opens to each of them.
 */
export function OpenTasks({
  project,
  groups,
  openTask,
  onOpen,
}: {
  project: CrewProject;
  groups: readonly RailGroup[];
  openTask: string | undefined;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(30_000);
  const timeOf = useTaskTime();
  const context = useWordContext(project);
  const [openFolds, setOpenFolds] = useState<ReadonlySet<string>>(new Set());
  const [limits, setLimits] = useState<Partial<Record<RailGroupId, number>>>({});
  const entries = useMemo(() => entriesOf(groups, openFolds, limits), [groups, openFolds, limits]);
  const motion = useListMotion(entries, (entry) => entry.key);
  const list = useRef<HTMLUListElement>(null);
  // The keyboard goes on to the first of the rows that were asked for.
  const [focusOn, setFocusOn] = useState<string | null>(null);
  useEffect(() => {
    if (focusOn === null) return;
    list.current?.querySelector<HTMLElement>(`[data-task-open="${focusOn}"]`)?.focus();
    setFocusOn(null);
  }, [focusOn]);

  const toggle = (key: string) =>
    setOpenFolds((known) => {
      const next = new Set(known);
      if (!next.delete(key)) next.add(key);
      return next;
    });

  /** What the person does once before its account can take it. */
  const signInOf = (task: CrewTask): ReactNode => {
    if (task.state !== 'waiting' || !('account' in task.worker)) return null;
    if (!needsAuthorization(context.workerOf(task))) return null;
    return <EngineFixButton account={task.worker.account} engine="desktop" />;
  };

  const draw = (entry: Entry): ReactNode => {
    switch (entry.kind) {
      case 'head':
        return (
          <h3 className={styles.head} data-tone={TONE[entry.group]}>
            <span className={styles.headDot} aria-hidden="true" />
            {t(`crew.rail.groups.${entry.group}`)}
            <span className={styles.headCount}>{format.number(entry.count)}</span>
          </h3>
        );
      case 'task': {
        const { text, tone } = taskLine(entry.task, context, t);
        return (
          <TaskRow
            action={signInOf(entry.task)}
            project={project.id}
            task={entry.task}
            member={context.memberOf(entry.task.member)}
            line={text}
            tone={tone}
            time={timeOf(entry.task, now)}
            isOpen={entry.task.id === openTask}
            isNested={entry.isNested}
            onOpen={onOpen}
          />
        );
      }
      case 'fold': {
        const [first] = entry.fold.tasks;
        return (
          first && (
            <Button
              className={styles.fold}
              data-fold-open=""
              aria-expanded={entry.isOpen}
              onPress={() => toggle(entry.key)}
            >
              <span className={styles.stack} aria-hidden="true">
                <TaskFace
                  project={project.id}
                  member={context.memberOf(first.member)}
                  task={first}
                  className={styles.stackFace}
                />
              </span>
              <span className={styles.foldWords}>
                <span className={styles.foldTitle}>
                  {t('crew.rail.fold', { count: entry.fold.tasks.length })}
                </span>
                <span className={styles.foldLine}>{waitWords(first, context, t)}</span>
              </span>
              <ChevronRight
                className={styles.chevron}
                data-open={entry.isOpen || undefined}
                aria-hidden="true"
              />
            </Button>
          )
        );
      }
      case 'more':
        return (
          <Button
            className={styles.more}
            onPress={() => {
              const group = groups.find((one) => one.id === entry.group);
              const limit = limits[entry.group] ?? GROUP_PAGE;
              const next = group?.rows[limit];
              if (next?.kind === 'task') setFocusOn(next.task.id);
              setLimits({ ...limits, [entry.group]: limit + GROUP_PAGE });
            }}
          >
            {t('crew.rail.more', { count: entry.left })}
          </Button>
        );
    }
  };

  if (motion.entries.length === 0) return null;
  return (
    <ul ref={list} className={styles.list} {...motion.listProps}>
      {motion.entries.map((entry) => (
        <li
          key={entry.key}
          {...motion.rowProps(entry)}
          className={entry.item.kind === 'head' ? styles.headItem : undefined}
        >
          {draw(entry.item)}
        </li>
      ))}
    </ul>
  );
}
