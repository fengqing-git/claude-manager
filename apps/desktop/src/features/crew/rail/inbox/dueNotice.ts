// The `crew_ask_due` notice as a toast in the window: a question of 駕駛員's nears or passed the
// time it is needed by, once a stage. The shell notifies the system too.
import type { TFunction } from 'i18next';
import type { Notice } from '@/ipc/types';
import type { ToastMessage } from '@/ui/Toast';

export function dueNoticeToast(
  notice: Notice,
  t: TFunction,
  open: (project: string, goal: string) => void,
): ToastMessage | null {
  if (notice.code !== 'crew_ask_due') return null;
  const { stage, project, goal, title, question } = notice.params ?? {};
  return {
    title: t(`crewPanels.notice.due.${stage === 'overdue' ? 'overdue' : 'soon'}`, {
      title: title || t('crew.goals.untitled'),
    }),
    ...(question ? { description: question } : {}),
    tone: 'warn',
    ...(project && goal
      ? { action: { label: t('crew.notice.view'), onAction: () => open(project, goal) } }
      : {}),
  };
}
