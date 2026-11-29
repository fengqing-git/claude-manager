import { useTranslation } from 'react-i18next';
import type { Team, TeamJob } from '@/ipc/types';
import { useOpenCards } from '../dispatch/useOpenCards';
import { dispatchWait } from '../dispatch/words';
import { cardStanding } from '../model/standing';
import { useWhen, windowWord } from '../words';

/**
 * Who has a task and what it waits for, in the few words under its title; `waitsFor` is the
 * title of the first task it waits for (or, held by an area lock, the first holder it can name),
 * read by the caller so a card needs no list of its own.
 */
export function useWhoLine(team: Team): (job: TeamJob, waitsFor?: string) => string {
  const { t } = useTranslation();
  const when = useWhen();
  const open = useOpenCards(team.id);
  return (job, waitsFor) => {
    const name = job.helperName;
    const standing = cardStanding(job, open);
    const progress = job.place?.progress;
    const waiting = job.waiting;
    if ((standing === 'queued' || standing === 'decide') && waiting) {
      // The card knows one title: the task it waits for first, or the first holder it can name.
      const held = dispatchWait(job, t, when.clock, open, () => waitsFor);
      if (held) return held;
      switch (waiting.reason) {
        case 'dependencies':
          return waitsFor
            ? t('teams.who.waitsFor', { title: waitsFor })
            : t('teams.who.waitsOthers');
        case 'workers_busy': {
          const members = team.roles.find((role) => role.id === job.place?.role)?.members ?? [];
          return members.length === 1
            ? t('teams.who.waitsSlot', { name: members[0]?.name ?? '' })
            : t('teams.who.waitsAnySlot');
        }
        case 'no_eligible_worker':
          return t('teams.who.noMembers');
        case 'dependency_dropped':
          return t('teams.who.dropped');
        case 'worker_unavailable':
          return waiting.worker
            ? t('teams.who.waitsWorker', { name: waiting.worker.name })
            : t('teams.who.waitsAnySlot');
        case 'rate_limited':
          return t('teams.who.rateLimited');
        case 'open_files_limit':
          return t('teams.who.openFiles');
        case 'worker_resting':
          if (waiting.rest === 'held') {
            return waiting.worker
              ? t('teams.who.waitsHeld', { name: waiting.worker.name })
              : t('teams.who.waitsHeldAnyone');
          }
          if (waiting.worker && waiting.until) {
            return t('teams.who.waitsWorkerUntil', {
              name: waiting.worker.name,
              time: when.clock(waiting.until),
            });
          }
          return waiting.worker
            ? t('teams.who.waitsWorker', { name: waiting.worker.name })
            : t('teams.who.waitsAnySlot');
        case 'factory_paused':
          return t('teams.who.paused');
        default:
          return t('teams.who.waitsAnySlot');
      }
    }
    if (standing === 'quotaWait' && waiting?.window) {
      return t('teams.who.limit', {
        name: name || waiting.worker?.name || '',
        window: windowWord(waiting.window, t),
      });
    }
    if (standing === 'review') return t('teams.who.review', { name });
    if (standing === 'done') return t('teams.who.accepted', { name });
    if (progress && progress.total > 0 && name) {
      return t('teams.who.step', {
        name,
        done: Math.min(progress.done + 1, progress.total),
        total: progress.total,
      });
    }
    return name;
  };
}
