import { useNavigate } from '@tanstack/react-router';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { taskSearch } from '@/features/teams/taskLink';
import { useDaemonEvents, useHost } from '@/ipc/DaemonProvider';
import { useTeamJobs } from '@/ipc/queries';
import type { TeamJob, TeamJobState } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { showToast, toastQueue } from '@/ui/Toast';
import { isWorking } from '../jobState';
import { forgetSteerDraft } from '../steer/useSteerSend';
import {
  arrivals,
  forgetJob,
  isInSight,
  isNoteworthy,
  markSeen,
  unseenCount,
  useSeenStore,
} from './seen';

/** Each reminder's words and mark: handed in is the review's clipboard, accepted the check. */
const TONES = { review: 'review', accepted: 'success', failed: 'warn', paused: 'neutral' } as const;

/**
 * Lets the person look away: a task that ends, fails or pauses out of sight says so in a toast
 * with the way to it; while the app is in the background the Dock counts what ended unseen,
 * and a failure bounces it once. Mounted once, in the main window.
 */
export function useTeamAttention(): void {
  const { t } = useTranslation();
  const host = useHost();
  const navigate = useNavigate();
  const { data: jobs } = useTeamJobs();
  const seen = useSeenStore((state) => state.seen);
  const before = useRef<Map<string, TeamJobState> | null>(null);
  const shown = useRef<number | null>(null);
  const reminders = useRef(new Map<string, string[]>());

  // A deleted task leaves nothing to remind of: its toasts close, and what was seen of it and
  // what was being written to it go.
  useDaemonEvents((event) => {
    if (event.event !== 'team.jobRemoved') return;
    const { id } = event.data;
    forgetJob(id);
    forgetSteerDraft(id);
    before.current?.delete(id);
    for (const key of reminders.current.get(id) ?? []) toastQueue.close(key);
    reminders.current.delete(id);
  });

  useEffect(() => {
    if (!jobs) return;
    const previous = before.current;
    before.current = new Map(jobs.map((job) => [job.id, job.state]));
    // What had already ended when the app started is not news.
    if (!previous) {
      markSeen(jobs.filter((job) => isNoteworthy(job.state)));
      return;
    }
    for (const job of arrivals(previous, jobs)) {
      // Done after a review is an acceptance; done straight from work is a task from before
      // work orders handing its work in, which reads as any task handed in.
      const was = previous.get(job.id);
      const isAccepted = job.state === 'done' && was !== undefined && !isWorking(was);
      const words: keyof typeof TONES =
        job.state === 'done'
          ? isAccepted
            ? 'accepted'
            : 'review'
          : (job.state as 'review' | 'failed' | 'paused');
      const wrapper = wrapperIn(t(`team.attention.${words}`, { helper: '', title: '' }));
      const headline = t(`team.attention.${words}`, {
        helper: job.helperName,
        title: nestQuotes(job.title, wrapper),
      });
      // Without a Dock icon to bounce, the shell makes this a system notification.
      if (job.state === 'failed' && !document.hasFocus())
        void host.requestAttention({ task: job.id, headline }).catch(() => {});
      if (isInSight(job.id)) {
        if (isNoteworthy(job.state)) markSeen([job]);
        continue;
      }
      const key = showToast({
        title: headline,
        tone: TONES[words],
        action: {
          label: t('team.attention.view'),
          onAction: () => view(job),
        },
      });
      reminders.current.set(job.id, [...(reminders.current.get(job.id) ?? []).slice(-4), key]);
    }

    // Tasks live on the 協作 page now, old and new alike: the account pages show none.
    function view(job: TeamJob) {
      void navigate({ to: '/team', search: taskSearch(job) });
    }
  }, [jobs, host, t, navigate]);

  const count = jobs ? unseenCount(jobs, seen) : null;
  useEffect(() => {
    if (count === null) return;
    if (count === shown.current) return;
    shown.current = count;
    void host.setBadgeCount(count > 0 ? count : null).catch(() => {});
  }, [count, host]);
}
