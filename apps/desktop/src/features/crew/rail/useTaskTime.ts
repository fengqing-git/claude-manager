import { useTranslation } from 'react-i18next';
import type { CrewTask } from '@/ipc/types';
import { useWhen } from '../useWhen';

export interface TaskTime {
  /** On the row. */
  text: string;
  /** What it measures, in words. */
  title: string;
}

/** Since when a task is as it is: at work, asking, done, or whatever else it became. */
function sinceOf(task: CrewTask): string {
  switch (task.state) {
    case 'working':
      return task.startedAt ?? task.since;
    case 'asking':
      return task.question?.at ?? task.since;
    case 'done':
      return task.settledAt ?? task.since;
    default:
      return task.since;
  }
}

/** How long a task has been as it is. */
export function useTaskTime(): (task: CrewTask, now: number) => TaskTime {
  const { t } = useTranslation();
  const when = useWhen();
  return (task, now) => {
    const { state } = task;
    if (state === 'closed') {
      const at = task.closed?.at ?? task.since;
      return {
        text: when.ago(at, now),
        title: t('crew.rail.time.closed', { time: when.clock(at) }),
      };
    }
    const at = sinceOf(task);
    return {
      text: when.short(at, now),
      title: t(`crew.rail.time.${state}`, { time: when.clock(at), span: when.span(at, now) }),
    };
  };
}
