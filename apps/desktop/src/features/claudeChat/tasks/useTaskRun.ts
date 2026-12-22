import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import { effortName, isEffort, modelLabel, NO_ROWS } from '../modelCatalog';
import type { BackgroundTask } from './taskModel';

export interface TaskRunWords {
  model: string;
  /** Null when the CLI named none. */
  effort: string | null;
  /** `Opus 5.5 · High`, for a line with little room. */
  short: string;
  /** The same as a phrase, for a tooltip and a screen reader. */
  full: string;
}

/** What ran it: a subagent, or another account's Claude taking a handed-over task. */
export type TaskRunSource = Pick<BackgroundTask, 'model' | 'effort'>;

/** A subagent's model and effort, in the words of the model menu; null when it has not said. */
export function useTaskRun(tabId: string): (task: TaskRunSource) => TaskRunWords | null {
  const { t } = useTranslation();
  const rows = useChatStore((state) => state.chats[tabId]?.modelChoices ?? NO_ROWS);
  return useMemo(
    () => (task) => {
      const model = modelLabel(task.model, rows);
      if (!model) return null;
      const effort = isEffort(task.effort) ? effortName(task.effort, t) : null;
      return effort
        ? {
            model,
            effort,
            short: `${model} · ${effort}`,
            full: t('chat.tasks.runWithEffort', { model, effort }),
          }
        : { model, effort, short: model, full: t('chat.tasks.run', { model }) };
    },
    [t, rows],
  );
}
