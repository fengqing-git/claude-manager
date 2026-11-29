import { useCallback, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { chooseTitle } from '@/features/terminal/conversationLabel';
import { useConversationIndex, useConversationLabels } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { type MapGoal, OTHER_GOAL } from './mapModel';

/**
 * What each goal goes by: its conversation's title as the conversation list gives it, else the
 * conversation of its first task, and the tasks of no known conversation together.
 */
export function useGoalTitles(
  leader: InstanceId | null,
  /** Titles known elsewhere, by session: a team's goals. They come first. */
  known?: ReadonlyMap<string, string>,
): (goal: MapGoal) => string {
  const { t } = useTranslation();
  const { data: index } = useConversationIndex(leader);
  const { data: labels } = useConversationLabels(leader);
  const titles = useMemo(() => {
    const own = new Map((labels?.labels ?? []).map((label) => [label.session, label.title]));
    const pasted = t('tabs.pastedContent');
    const result = new Map<string, string>();
    for (const conversation of index?.conversations ?? []) {
      const title = chooseTitle(
        {
          custom: own.get(conversation.session) || null,
          cli: conversation.title
            ? { title: conversation.title, isCustom: conversation.isTitleCustom }
            : null,
          given: conversation.givenTitle ?? null,
          said: conversation.prompt ?? null,
          wasPasted: conversation.isPasteOnly,
        },
        pasted,
      );
      if (title) result.set(conversation.session, title);
    }
    return result;
  }, [index, labels, t]);
  return useCallback(
    (goal: MapGoal) => {
      if (goal.key === OTHER_GOAL) return t('teamMap.goal.other');
      const named = known?.get(goal.key.toLowerCase()) ?? titles.get(goal.key.toLowerCase());
      if (named) return named;
      return t('teamMap.goal.untitled', { title: goal.tasks[0]?.job.title ?? '' });
    },
    [titles, known, t],
  );
}
