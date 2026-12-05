import { Button } from 'react-aria-components';
import styles from './Machines.module.css';
import type { TaskName } from './useTaskNames';

/** The task something runs for, opening it when its goal is known. */
export function TaskLink({
  task,
  name,
  onOpen,
}: {
  task: string | undefined;
  name: TaskName | undefined;
  onOpen: (goal: string, task: string) => void;
}) {
  if (!task || !name) return null;
  const { goal, title } = name;
  if (!goal) return <span className={styles.task}>{title}</span>;
  return (
    <Button className={styles.taskLink} onPress={() => onOpen(goal, task)}>
      {title}
    </Button>
  );
}
