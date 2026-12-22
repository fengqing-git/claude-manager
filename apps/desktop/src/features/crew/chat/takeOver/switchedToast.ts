import type { TFunction } from 'i18next';
import type { CrewGoal } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import type { ToastMessage } from '@/ui/Toast';

/** How recent a change must be to be news: an older one is only in the conversation. */
const FRESH_MS = 60_000;

/**
 * Once for each time the daemon moved a goal on by itself: its lead went on in a new
 * conversation, the record of the one before grown large or gone, or another lead card took over
 * before the lead's usage ran out.
 */
export function switchedToast(
  goal: CrewGoal,
  told: Set<string>,
  t: TFunction,
  now: number,
): ToastMessage | null {
  const change = goal.leadChanges?.at(-1);
  if (!change) return null;
  const { cause } = change;
  if (cause !== 'record_too_large' && cause !== 'record_missing' && cause !== 'nearly_full') {
    return null;
  }
  if (now - Date.parse(change.at) > FRESH_MS) return null;
  const key = `${goal.id} ${change.at}`;
  if (told.has(key)) return null;
  told.add(key);
  const title = goal.title || t('crew.goals.untitled');
  if (cause === 'nearly_full') {
    const from = spacedName(change.from?.name ?? t('crew.lead.name'));
    return {
      title: t('crew.lead.ahead.title', { title, to: change.to.name }),
      description: tightenPunctuation(t('crew.lead.ahead.body', { from })),
    };
  }
  return {
    title: t('crew.anew.switched', { title }),
    description: t(cause === 'record_missing' ? 'crew.anew.missingBody' : 'crew.anew.switchedBody'),
  };
}
