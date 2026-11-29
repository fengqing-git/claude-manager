import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import { isEffort, type ModelChoice, mainModels, modelLabel } from '../modelCatalog';
import type { BackgroundTask } from './taskModel';

const NO_OPTIONS: readonly string[] = [];
const NO_CHOICES: readonly ModelChoice[] = [];

export interface TaskRunWords {
  model: string;
  /** Null when the CLI named none, or one the model menu has no words for. */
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
  const options = useChatStore((state) => state.chats[tabId]?.modelOptions ?? NO_OPTIONS);
  const choices = useChatStore((state) => state.chats[tabId]?.modelChoices ?? NO_CHOICES);
  return useMemo(() => {
    const rows = mainModels(choices, options);
    return (task) => {
      const model = modelLabel(task.model, rows);
      if (!model) return null;
      const effort = isEffort(task.effort) ? t(`chat.effort.${task.effort}`) : null;
      return effort
        ? {
            model,
            effort,
            short: `${model} · ${effort}`,
            full: t('chat.tasks.runWithEffort', { model, effort }),
          }
        : { model, effort, short: model, full: t('chat.tasks.run', { model }) };
    };
  }, [t, choices, options]);
}
