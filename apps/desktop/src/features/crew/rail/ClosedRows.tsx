import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useNow } from '@/lib/useFormat';
import { taskLine } from '../model/taskWords';
import { useWordContext } from '../useWordContext';
import styles from './ClosedTasks.module.css';
import { mergedWords } from './results';
import { TaskRow } from './TaskRow';
import { useTaskTime } from './useTaskTime';

/**
 * Closed tasks as rows: how each ended (a merged one, whether its work reached the work branch),
 * and when.
 */
export function ClosedRows({
  project,
  tasks,
  openTask,
  onOpen,
}: {
  project: CrewProject;
  /** `undefined` while they are read. */
  tasks: readonly CrewTask[] | undefined;
  openTask: string | undefined;
  onOpen: (task: string, at: 'side' | 'middle') => void;
}) {
  const { t } = useTranslation();
  const now = useNow(60_000);
  const timeOf = useTaskTime();
  const context = useWordContext(project);
  const motion = useListMotion(tasks, (task) => task.id);
  return (
    <ul className={styles.list} {...motion.listProps}>
      {motion.entries.map((entry) => {
        const task = entry.item;
        const { text: line, tone } = mergedWords(task, t) ?? taskLine(task, context, t);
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
  );
}
