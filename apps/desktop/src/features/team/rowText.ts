import { useTranslation } from 'react-i18next';
import { stepLine } from '@/features/claudeChat/team/stepLine';
import type { TeamJob } from '@/ipc/types';
import { isWorktreeQueued } from './boardModel';
import { isWorking } from './jobState';
import { noteWords } from './orders/noteWords';
import { plainSummary } from './plainSummary';
import { asksOf, stateWord } from './question/question';

export type LineTone = 'step' | 'quiet' | 'failed' | 'paused' | 'review' | 'changes' | 'asks';

/** What a row says after who does it: the step now, what came of it, or why it stopped. */
export function useOutcomeLine(job: TeamJob): { text: string; tone: LineTone } {
  const { t } = useTranslation();
  const files = t('team.card.changedFiles', { count: job.changedFiles ?? 0 });
  if (isWorking(job.state)) {
    if (job.cancelling) return { text: t('teamOrders.detail.cancelling'), tone: 'quiet' };
    if (job.state === 'pausing') return { text: t('team.list.outcome.pausing'), tone: 'quiet' };
    if (isWorktreeQueued(job)) {
      return {
        text: t('team.list.outcome.worktreeQueued', { count: job.worktreeQueue?.ahead ?? 0 }),
        tone: 'quiet',
      };
    }
    const line = job.step ? stepLine(job.step, t) : null;
    if (line) {
      return {
        text: [line.label, line.detail, line.after].filter(Boolean).join(' '),
        tone: 'step',
      };
    }
    return {
      text: t(
        job.state === 'starting' ? 'team.list.outcome.starting' : 'team.list.outcome.working',
      ),
      tone: 'quiet',
    };
  }
  switch (job.state) {
    case 'waiting_answer': {
      const asks = asksOf(job);
      return { text: stateWord(t, job.state, asks), tone: asks === 'main' ? 'quiet' : 'asks' };
    }
    case 'queued':
      return { text: t('team.list.outcome.queued'), tone: 'quiet' };
    case 'review':
      return {
        text: job.reviewing ? t('teamOrders.row.reviewing') : t('teamOrders.row.awaitingReview'),
        tone: 'review',
      };
    case 'changes_requested':
      return {
        text: noteWords(t, job) ?? t('team.list.outcome.changes_requested'),
        tone: 'changes',
      };
    case 'failed':
      return { text: noteWords(t, job) ?? t('team.list.outcome.failed'), tone: 'failed' };
    case 'paused':
      return { text: noteWords(t, job) ?? t('team.list.outcome.paused'), tone: 'paused' };
    case 'done':
      return {
        text: plainSummary(job.summary) || t('team.list.outcome.done', { files }),
        tone: 'quiet',
      };
    default:
      return { text: t('team.list.outcome.cancelled', { files }), tone: 'quiet' };
  }
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/**
 * A row's time in as few letters as the language allows, so titles keep their room: English
 * says 「51m」「2h」「3d」; languages whose words are short already return null and keep theirs.
 */
export function compactSpan(milliseconds: number, locale: string): string | null {
  if (!/^en/i.test(locale)) return null;
  const span = Math.max(0, milliseconds);
  const unit = (value: number, name: 'minute' | 'hour' | 'day') =>
    new Intl.NumberFormat(locale, { style: 'unit', unit: name, unitDisplay: 'narrow' }).format(
      value,
    );
  if (span < MINUTE) return unit(0, 'minute').replace('0', '<1');
  if (span < HOUR) return unit(Math.floor(span / MINUTE), 'minute');
  if (span < DAY) return unit(Math.floor(span / HOUR), 'hour');
  return unit(Math.floor(span / DAY), 'day');
}
