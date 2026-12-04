import { Clock, Zap } from 'lucide-react';
import { memo, type ReactNode } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewTask } from '@/ipc/types';
import { isUnseen, useSeenStore } from '../attention/seenStore';
import type { LineTone } from '../model/words';
import { TaskFace } from '../people/TaskFace';
import { useRunsWith } from '../useRunsWith';
import styles from './TaskRow.module.css';
import type { TaskTime } from './useTaskTime';

/** Two bolts for this one, as on its card. */
const FASTEST = 'ultrafast';

/**
 * One task: who does it, its title, one line on how it goes, what it works with, when, and a dot
 * while its result has not been looked at. Pressed it opens at the side, ⌘-pressed in the middle.
 */
export const TaskRow = memo(function TaskRow({
  project,
  task,
  member,
  line,
  tone,
  time,
  isOpen,
  isNested = false,
  action = null,
  onOpen,
}: {
  project: string;
  task: CrewTask;
  member: CrewMember | undefined;
  line: string;
  tone: LineTone;
  time: TaskTime;
  /** It shows in the middle. */
  isOpen: boolean;
  /** Under a folded row that is open. */
  isNested?: boolean;
  /** A button of its own at the end of its line. */
  action?: ReactNode;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}) {
  const { t } = useTranslation();
  const isNew = useSeenStore((state) => isUnseen(task, state.seen));
  const unread = task.unread ?? 0;
  const name = task.memberName;
  const runs = useRunsWith(task);
  const runsTip = [
    runs.words.sentence,
    runs.speed ? t('crewLineup.speed.is', { tier: runs.speed }) : null,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  const label = [
    task.title,
    name,
    line,
    runsTip,
    task.ref,
    time.title,
    isNew ? t('crew.rail.unseen') : null,
    unread > 0 ? t('crew.rail.unread', { count: unread }) : null,
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
  const row = (
    <Button
      className={styles.row}
      data-task-open={task.id}
      data-tone={tone}
      data-nested={isNested || undefined}
      data-open={isOpen || undefined}
      aria-current={isOpen || undefined}
      aria-label={label}
      onPress={(event) => onOpen(task.id, event.metaKey || event.ctrlKey ? 'middle' : 'side')}
    >
      <TaskFace
        project={project}
        member={member}
        task={task}
        tone={task.state === 'working' || tone === 'you' ? tone : undefined}
        className={styles.face}
      />
      <span className={styles.words}>
        <span className={styles.top}>
          <span className={styles.title} title={task.title}>
            {task.title}
          </span>
          {task.ref && <span className={styles.ref}>{task.ref}</span>}
          <span className={styles.time} title={time.title}>
            {time.text}
          </span>
        </span>
        <span className={styles.bottom}>
          <span key={line} className={styles.line} title={line}>
            {line}
          </span>
          <span className={styles.runs} title={runsTip}>
            <span className={styles.runsText}>
              {[runs.words.model, runs.words.effort].filter(Boolean).join(' · ')}
            </span>
            {runs.speed && <Zap className={styles.speed} aria-hidden="true" />}
            {runs.speed && task.tier === FASTEST && (
              <Zap className={styles.speed} aria-hidden="true" />
            )}
          </span>
          {unread > 0 && <Clock className={styles.unread} aria-hidden="true" />}
          {isNew && <span className={styles.dot} aria-hidden="true" />}
        </span>
      </span>
    </Button>
  );
  if (action === null) return row;
  return (
    <div className={styles.withAction}>
      {row}
      <span className={styles.action}>{action}</span>
    </div>
  );
});
