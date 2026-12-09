import { useQueryClient } from '@tanstack/react-query';
import { CircleStop } from 'lucide-react';
import { useRef } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useDaemonMutation } from '@/ipc/mutations';
import type { CrewGoal, CrewTask } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { Tooltip } from '@/ui/Tooltip';
import { putGoal, putTask } from '../crewMutations';
import { useRefusal } from '../useRefusal';
import styles from './StopWithTasks.module.css';

const NONE: readonly CrewTask[] = [];

/** What stopping a goal whole stops besides 駕駛員: its tasks that work or wait. */
export function stoppedWith(goal: string, tasks: readonly CrewTask[]): readonly CrewTask[] {
  return tasks.filter(
    (task) => task.goal === goal && (task.state === 'working' || task.state === 'waiting'),
  );
}

/**
 * Beside Stop while 駕駛員's turn runs: stop the turn and the goal's tasks together. Its toast
 * lets the tasks go on again.
 */
export function StopWithTasks({ goal }: { goal: CrewGoal }) {
  const { t } = useTranslation();
  const client = useDaemon();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const { data: tasks = NONE } = useCrewOpenTasks(goal.project);
  const stopping = stoppedWith(goal.id, tasks);
  const count = stopping.length;

  const resume = async (ids: readonly string[]) => {
    const text = t('crew.task.goOnMessage');
    const answers = await Promise.allSettled(
      ids.map((task) => client.call('crew.send', { task, text })),
    );
    for (const answer of answers) {
      if (answer.status === 'fulfilled') putTask(queryClient, answer.value.task);
    }
    const failed = answers.find((answer) => answer.status === 'rejected');
    if (failed) refuse(failed.reason);
  };

  const ids = useRef<readonly string[]>([]);
  // On the mutation itself: the choice goes away with the turn, before the answer comes.
  const stop = useDaemonMutation('crew.stopGoal', {
    onSuccess(stopped) {
      putGoal(queryClient, stopped);
      const tasksStopped = ids.current;
      showToast({
        title: t('crew.stopAll.done', { count: tasksStopped.length }),
        action: { label: t('crew.task.goOn'), onAction: () => void resume(tasksStopped) },
      });
    },
    onError: refuse,
  });
  if (count === 0) return null;

  const label = t('crew.stopAll.label', { count });
  return (
    <Tooltip content={t('crew.stopAll.tip')}>
      <Button
        className={styles.stop}
        aria-label={label}
        isPending={stop.isPending}
        onPress={() => {
          ids.current = stopping.map((task) => task.id);
          stop.mutate({ goal: goal.id });
        }}
      >
        <CircleStop size={14} strokeWidth={2} aria-hidden="true" />
        <span className={styles.words}>{label}</span>
      </Button>
    </Tooltip>
  );
}
