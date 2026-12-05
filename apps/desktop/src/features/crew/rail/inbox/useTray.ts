// The project's tray: what its inbox says waits for the person, and each task that waits for
// them that it says nothing of. Words typed into a card that goes unsent are said so.
import { useEffect, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewInbox } from '@/ipc/crewOpsQueries';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import { showToast } from '@/ui/Toast';
import { signInWaiters, type TrayEntry, trayOf } from '../../model/inbox';
import { forgetReply, useReplies } from './useReplies';

export function useTray(project: string): {
  entries: TrayEntry[];
  /** Tasks a sign-in's card stands for, which the rail lists where they stand. */
  aside: ReadonlySet<string>;
  isRead: boolean;
} {
  const { data: inbox } = useCrewInbox(project);
  const { data: tasks } = useCrewOpenTasks(project);
  const entries = useMemo(() => trayOf(inbox?.items ?? [], tasks), [inbox, tasks]);
  const aside = useMemo(() => signInWaiters(inbox?.items ?? [], tasks ?? []), [inbox, tasks]);
  return { entries, aside, isRead: inbox !== undefined };
}

/** What is answered elsewhere while the person writes to it is said, not silently lost. */
export function useLostDrafts(project: string, entries: readonly TrayEntry[], isRead: boolean) {
  const { t } = useTranslation();
  const known = useRef<{ project: string; cards: ReadonlyMap<string, string> } | null>(null);
  useEffect(() => {
    if (!isRead) return;
    const cards = new Map(
      entries.flatMap((entry) =>
        entry.kind === 'item'
          ? [[entry.key, entry.task?.title ?? entry.item.title ?? ''] as const]
          : [],
      ),
    );
    const before = known.current;
    known.current = { project, cards };
    if (before?.project !== project) return;
    const { drafts, sending } = useReplies.getState();
    for (const [card, about] of before.cards) {
      if (cards.has(card) || sending[card] || !drafts[card]?.trim()) continue;
      forgetReply(card);
      showToast({
        title: about ? t('crewRail.tray.gone', { title: about }) : t('crewRail.tray.goneBare'),
        tone: 'warn',
      });
    }
  }, [project, entries, isRead, t]);
}
