import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { BackgroundTask, TaskKind } from './taskModel';

export const TASK_KIND_KEYS = {
  agent: 'chat.tasks.kindAgent',
  shell: 'chat.tasks.kindShell',
  monitor: 'chat.tasks.kindMonitor',
  workflow: 'chat.tasks.kindWorkflow',
  other: 'chat.tasks.kindOther',
} as const satisfies Record<TaskKind, string>;

/** What a task is called, wherever it is shown. */
export function useTaskWords() {
  const { t } = useTranslation();
  return useMemo(
    () => ({
      kind: (task: BackgroundTask) => t(TASK_KIND_KEYS[task.kind]),
      title: (task: BackgroundTask) => task.title || task.detail || t('chat.tasks.untitled'),
    }),
    [t],
  );
}
