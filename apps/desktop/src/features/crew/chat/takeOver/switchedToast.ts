import type { TFunction } from 'i18next';
import type { CrewGoal } from '@/ipc/types';
import type { ToastMessage } from '@/ui/Toast';

/** How recent a change must be to be news: an older one is only in the conversation. */
const FRESH_MS = 60_000;

/**
 * Once for each time: the daemon had a goal's lead go on in a new conversation by itself, the
 * record of the one before too large to take up again.
 */
export function switchedToast(
  goal: CrewGoal,
  told: Set<string>,
  t: TFunction,
  now: number,
): ToastMessage | null {
  const change = goal.leadChanges?.at(-1);
  if (change?.cause !== 'record_too_large' || now - Date.parse(change.at) > FRESH_MS) return null;
  const key = `${goal.id} ${change.at}`;
  if (told.has(key)) return null;
  told.add(key);
  const title = goal.title || t('crew.goals.untitled');
  return {
    title: t('crew.anew.switched', { title }),
    description: t('crew.anew.switchedBody'),
  };
}
