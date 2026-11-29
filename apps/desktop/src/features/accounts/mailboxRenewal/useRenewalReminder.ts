import { useCallback, useEffect, useState } from 'react';
import { isDialogOpen } from '@/features/claudeChat/kit/isDialogOpen';
import type { InstanceView } from '@/ipc/types';
import { type DueView, dueViews, RenewalSchedule } from './renewalSchedule';

/** What can mark another dialog opening or closing. */
const DIALOG_ATTRIBUTES = ['aria-modal', 'role', 'data-modal-overlay'];

/**
 * Whether the renewal reminder shows, and for which accounts. It follows the accounts'
 * statuses, however they were started, and never takes the place of another dialog: while
 * one is open it waits for it to close.
 */
export function useRenewalReminder(views: readonly InstanceView[] | undefined) {
  const [schedule] = useState(() => new RenewalSchedule());
  const [isOpen, setOpen] = useState(false);
  const [, setLook] = useState(0);
  const lookAgain = useCallback(() => setLook((count) => count + 1), []);

  useEffect(() => {
    if (!views) return;
    schedule.observe(views);
    lookAgain();
  }, [schedule, views, lookAgain]);

  const shown = views ? dueViews(views) : [];
  const isDue = !isOpen && !!views && schedule.isDue(views, Date.now());

  useEffect(() => {
    if (isOpen || !views) return;
    if (!isDue) {
      const wake = schedule.nextWake(views, Date.now());
      if (wake === null) return;
      const timer = window.setTimeout(lookAgain, Math.max(0, wake - Date.now()));
      return () => window.clearTimeout(timer);
    }
    if (!isDialogOpen()) {
      setOpen(true);
      return;
    }
    const observer = new MutationObserver(() => {
      if (!isDialogOpen()) lookAgain();
    });
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: DIALOG_ATTRIBUTES,
    });
    return () => observer.disconnect();
  });

  // Every account renewed or stopped while it was open: nothing is left to say.
  const hasNone = shown.length === 0;
  useEffect(() => {
    if (isOpen && hasNone) setOpen(false);
  }, [isOpen, hasNone]);

  const close = useCallback(
    (accounts: readonly DueView[]) => {
      schedule.snooze(accounts, Date.now());
      setOpen(false);
    },
    [schedule],
  );

  return { isOpen: isOpen && !hasNone, accounts: shown, close };
}
