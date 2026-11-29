import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { useTeamJobs, useTeamQuota } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { useFormat } from '@/lib/useFormat';
import type { NeedsYou } from '../boardModel';
import { stateWord } from '../question/question';
import { quotaWaitAccount } from '../quotaModel';
import { noteWords } from './noteWords';
import { hasWorker } from './orderModel';
import { taskNames } from './taskTitle';

/** A time later today as 「18:30」; another day with its date. */
export function useClock(): (at: string) => string {
  const format = useFormat();
  return (at) => {
    const when = new Date(at);
    const isToday = when.toDateString() === new Date().toDateString();
    return isToday
      ? new Intl.DateTimeFormat(format.locale, { hour: '2-digit', minute: '2-digit' }).format(when)
      : format.dateTime(at);
  };
}

/**
 * Why a waiting task's workers rest, in a row's few words or the detail's sentence: which usage
 * window it waits for and whose, or that its worker only stopped taking new tasks.
 */
export function useRestWords(): (job: TeamJob, length: 'short' | 'full') => string | null {
  const { t } = useTranslation();
  const clock = useClock();
  const { data: quotas } = useTeamQuota();
  return (job, length) => {
    const waiting = job.waiting;
    if (waiting?.reason !== 'worker_resting' || !waiting.rest) return null;
    const time = waiting.until ? clock(waiting.until) : '';
    const isFull = length === 'full';
    if (waiting.rest === 'quota' && waiting.window) {
      const account = quotaWaitAccount(job, quotas);
      if (account?.isNearlyFull) {
        return isFull
          ? t(`teamOrders.restingDetail.nearlyFull.${waiting.window}`, { name: account.name, time })
          : t('teamOrders.resting.nearlyFull', { name: account.name });
      }
      if (account) {
        return isFull
          ? t(`teamOrders.restingDetail.window.${waiting.window}`, { name: account.name, time })
          : t(`teamOrders.resting.window.${waiting.window}`, { name: account.name, time });
      }
      return isFull
        ? t(`teamOrders.restingDetail.windowAnyone.${waiting.window}`, { time })
        : t(`teamOrders.resting.windowAnyone.${waiting.window}`, { time });
    }
    const named = hasWorker(job) && job.helperName;
    const key = `${waiting.rest}${named ? '' : 'Anyone'}` as const;
    const group = isFull ? 'restingDetail' : 'resting';
    return t(`teamOrders.${group}.${key}`, { name: job.helperName, time });
  };
}

/** What a row in 需要你處理 says, in a few words; the detail says the whole of it. */
export function useNeedsWords(): (job: TeamJob, needs: NeedsYou) => string {
  const { t } = useTranslation();
  const dropped = useDroppedWords();
  return (job, needs) => {
    switch (needs.kind) {
      case 'question':
        return stateWord(t, 'waiting_answer', needs.to);
      case 'dependencyDropped':
        return dropped(job);
      case 'failed':
        return noteWords(t, job) ?? t('teamOrders.needs.failed');
      case 'workerUnavailable':
        return t('teamOrders.needs.workerUnavailable', { name: job.helperName });
      default:
        return t(`teamOrders.needs.${needs.kind}`);
    }
  };
}

/**
 * Why a task cannot start because what it waits on will not be accepted, named per that task's
 * state when it is still listed: cancelled, failed, deleted, or in general.
 */
export function droppedWords(
  t: TFunction,
  job: TeamJob,
  find: (id: string) => TeamJob | undefined,
  list: (items: readonly string[]) => string,
): string {
  const ids = job.waiting?.jobs ?? [];
  const found = ids.map((id) => find(id));
  const states = new Set(found.map((other) => other?.state ?? 'deleted'));
  const [only] = states;
  // Deleted tasks have no title left to name them by, only how many they were.
  if (states.size === 1 && only === 'deleted') {
    return t('teamOrders.dropped.deleted', { count: ids.length });
  }
  const tasks = taskNames(
    t,
    found.map((other) => other?.title),
    list,
  );
  const key = states.size === 1 && (only === 'cancelled' || only === 'failed') ? only : 'other';
  return tightenPunctuation(t(`teamOrders.dropped.${key}`, { tasks }));
}

/** droppedWords against the board's tasks, for the page. */
export function useDroppedWords(): (job: TeamJob) => string {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: jobs } = useTeamJobs();
  return (job) => droppedWords(t, job, (id) => jobs?.find((other) => other.id === id), format.list);
}
