import { ChevronRight } from 'lucide-react';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { formatElapsed } from '../format';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM } from '../kit/icons';
import { useNow } from '../useNow';
import { TaskBranch } from './TaskCard';
import styles from './TaskLine.module.css';
import { TaskRun } from './TaskRun';
import { type BackgroundTask, isFinished, taskDuration } from './taskModel';
import { showTasks } from './tasksActions';
import { useTaskRun } from './useTaskRun';
import { useTaskWords } from './useTaskWords';

const NO_TASKS: readonly BackgroundTask[] = [];

/** One quiet line in the conversation for work that lives in the tasks panel, and the way there. */
export function TaskLine({ tabId, tools }: { tabId: string; tools: readonly ToolItem[] }) {
  const { t } = useTranslation();
  const words = useTaskWords();
  const runOf = useTaskRun(tabId);
  const all = useChatStore((state) => state.chats[tabId]?.tasks ?? NO_TASKS);
  const ids = useMemo(() => tools.map((tool) => tool.id), [tools]);
  const tasks = useMemo(() => all.filter((task) => ids.includes(task.id)), [all, ids]);
  const running = tasks.filter((task) => !isFinished(task));
  const now = useNow(running.length > 0);
  const [only] = tasks;
  if (!only) return null;
  const isSingle = tasks.length === 1;
  const text = isSingle
    ? t('chat.tasks.line', { kind: words.kind(only), title: words.title(only) })
    : running.length > 0
      ? t('chat.tasks.lineManyRunning', { count: tasks.length, running: running.length })
      : t('chat.tasks.lineMany', { count: tasks.length });
  const duration = isSingle ? taskDuration(only, now) : null;
  const run = isSingle ? runOf(only) : null;
  const failed = tasks.filter((task) => task.state === 'failed').length;
  const stopped = tasks.filter((task) => task.state === 'stopped').length;
  return (
    <button type="button" className={styles.line} onClick={() => showTasks(tabId, ids)}>
      {running.length > 0 && <DotsSpinner isSmall label={t('chat.tasks.working')} />}
      <span className={styles.text}>{text}</span>
      {isSingle && only.branch && <TaskBranch branch={only.branch} className={styles.branch} />}
      {run && <TaskRun run={run} className={styles.run} />}
      {duration !== null && <span className={styles.time}>{formatElapsed(duration)}</span>}
      {failed > 0 && <span className={styles.failed}>{t('chat.tasks.failed')}</span>}
      {stopped > 0 && <span className={styles.time}>{t('chat.tasks.stopped')}</span>}
      <span className="visually-hidden">{t('chat.tasks.lineOpen')}</span>
      <ChevronRight {...ICON_SM} />
    </button>
  );
}
