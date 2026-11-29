import type { TFunction } from 'i18next';
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { eligibleEntries } from '@/features/team/orders/eligibility';
import {
  eligibilityOf,
  hasWorker,
  isOpenToAnyone,
  roundOf,
} from '@/features/team/orders/orderModel';
import { taskNames } from '@/features/team/orders/taskTitle';
import { useRestWords } from '@/features/team/orders/waitWords';
import { asksOf, questionOf } from '@/features/team/question/question';
import { useHostAgents, useInstances, useTeamJobs } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { useFormat } from '@/lib/useFormat';
import { useStateWord } from './JobStateChip';
import { stepLine } from './stepLine';

/** Short phrases the conversation shows for why a waiting task has not started. */
export function waitingPhrase(
  job: TeamJob,
  jobs: readonly TeamJob[] | undefined,
  t: TFunction,
  list: (names: readonly string[]) => string,
  locale: string,
): string | null {
  const waiting = job.waiting;
  if (!waiting) return null;
  if (waiting.reason === 'dependencies') {
    const titles = (waiting.jobs ?? []).map(
      (id) => jobs?.find((candidate) => candidate.id === id)?.title,
    );
    return titles.length > 0
      ? tightenPunctuation(t('teamOrders.row.waitsFor', { tasks: taskNames(t, titles, list) }))
      : null;
  }
  const until = (waiting as { until?: string }).until;
  const time = until
    ? new Date(until).toLocaleTimeString(locale, { hour: '2-digit', minute: '2-digit' })
    : '';
  // Reasons newer than this app keep quiet rather than show a key.
  const phrase = t(`teamOrders.waiting.${waiting.reason}`, {
    name: job.helperName,
    time,
    until: time,
    defaultValue: '',
  });
  return phrase || null;
}

/**
 * Everything about a task in a few lines, for the pointer resting on its row: its title,
 * state, round and priority, who, and what it waits on or does now.
 */
export function useTaskDetail(): (job: TeamJob) => string {
  const { t } = useTranslation();
  const word = useStateWord();
  const rest = useRestWords();
  const format = useFormat();
  const { data: jobs } = useTeamJobs();
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  return useCallback(
    (job) => {
      const state = job.state;
      const facts = [
        word(state, asksOf(job)),
        roundOf(job) > 1 ? t('teamChat.task.round', { round: roundOf(job) }) : null,
        job.priority !== 'normal'
          ? t('teamOrders.priority.spoken', { priority: t(`teamOrders.priority.${job.priority}`) })
          : null,
      ].filter(Boolean);
      const eligibility = eligibilityOf(job);
      const who = hasWorker(job)
        ? t('teamTree.row.helper', { helper: job.helperName })
        : isOpenToAnyone(eligibility)
          ? t('teamOrders.row.anyoneSpoken')
          : t('teamOrders.row.eligibleSpoken', {
              names: format.list(
                eligibleEntries(eligibility, instances, agents, t).map((entry) => entry.name),
              ),
            });
      const step = job.step && state === 'working' ? stepLine(job.step, t) : null;
      const now =
        questionOf(job)?.question ??
        rest(job, 'short') ??
        waitingPhrase(job, jobs, t, format.list, format.locale) ??
        (step ? [step.label, step.detail, step.after].filter(Boolean).join(' ') : null) ??
        job.note ??
        null;
      return [job.title, facts.join(' · '), who, now ? now.slice(0, 200) : null]
        .filter(Boolean)
        .join('\n');
    },
    [t, word, rest, format, jobs, instances, agents],
  );
}
