import { Check } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import styles from '../Markdown.module.css';

/** The box of a task in a list: it says how the task stands, and is not one to press. */
export function TaskMark({ isDone }: { isDone: boolean }) {
  const { t } = useTranslation();
  return (
    <span
      className={styles.taskMark}
      data-done={isDone || undefined}
      role="img"
      aria-label={t(isDone ? 'chat.markdown.taskDone' : 'chat.markdown.taskOpen')}
    >
      {isDone && <Check size={10} strokeWidth={3} aria-hidden="true" />}
    </span>
  );
}
