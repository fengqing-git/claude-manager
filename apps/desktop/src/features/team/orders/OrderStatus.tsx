import { CircleAlert, ClipboardCheck, Clock3, FileStack, Link2, Undo2, Zap } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { DesktopAppIcon } from '@/features/accounts/desktop/desktopIcon';
import { restartClock } from '@/features/teams/learning/budget';
import { useTeamJobs } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { useFormat } from '@/lib/useFormat';
import type { NeedsYou } from '../boardModel';
import styles from './OrderStatus.module.css';
import { blockersOf, hasWorker, unknownWaitReason } from './orderModel';
import { taskNames } from './taskTitle';
import { useLeaders } from './useLeaders';
import { useDroppedWords, useRestWords } from './waitWords';

interface Status {
  tone: string;
  icon: ReactNode;
  text: string;
  /** Something is happening about it right now: the mark breathes. */
  isLive?: boolean;
}

/**
 * Where a task stands in the queue or its review, in one calm sentence under its header: what
 * it waits for and why, who reviews it, who fixes it, or what the person has to do. Nothing for
 * tasks at work or ended.
 */
export function OrderStatus({ job, needs }: { job: TeamJob; needs: NeedsYou | null }) {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: jobs } = useTeamJobs();
  const leaders = useLeaders();
  /** Other tasks a sentence names: by their titles, never their numbers. */
  const named = (others: readonly TeamJob[]) =>
    taskNames(
      t,
      others.map((other) => other.title),
      format.list,
    );
  const restWords = useRestWords();
  const dropped = useDroppedWords();
  const byId = new Map((jobs ?? []).map((other) => [other.id, other]));
  const leaderName =
    leaders.find((entry) => entry.view.instance.id === job.leader)?.view.instance.name ?? '';

  const statusOf = (): Status | null => {
    if (needs?.kind === 'noConversation' || needs?.kind === 'unreviewed') {
      return {
        tone: 'warn',
        icon: <CircleAlert />,
        text: t(`teamOrders.needsDetail.${needs.kind}`),
      };
    }
    // Nothing is wrong: the review waits for 桌面版, calmly, in the review's own tone.
    if (needs?.kind === 'inDesktop') {
      return {
        tone: 'review',
        icon: <DesktopAppIcon />,
        text: t('teamOrders.needsDetail.inDesktop'),
      };
    }
    if (needs?.kind === 'reviewStopped') {
      const why = needs.run.reason
        ? t(`teamOrders.acceptanceReason.${needs.run.reason}`)
        : (needs.run.note ?? '');
      return {
        tone: 'warn',
        icon: <CircleAlert />,
        text: t('teamOrders.needsDetail.reviewStopped', { why }),
      };
    }
    if (job.state === 'review') {
      return job.reviewing
        ? {
            tone: 'review',
            icon: <ClipboardCheck />,
            text: t('teamOrders.acceptance.reviewing'),
            isLive: true,
          }
        : { tone: 'review', icon: <ClipboardCheck />, text: t('teamOrders.acceptance.review') };
    }
    if (job.state !== 'queued' && job.state !== 'changes_requested') return null;
    const isChanges = job.state === 'changes_requested';
    const tone = isChanges ? 'changes' : 'queued';
    const icon = isChanges ? <Undo2 /> : <Clock3 />;
    const blockers = blockersOf(job, byId);
    const waiting = job.waiting;
    if (blockers.length > 0) {
      const tasks = named(blockers);
      return {
        tone,
        icon: <Link2 />,
        text: tightenPunctuation(t('teamOrders.detail.waitingFor', { tasks })),
      };
    }
    const reason = waiting?.reason;
    switch (reason) {
      case undefined:
      case 'dependencies':
        // What it waited on is done or gone from the list: it starts on the next pass.
        break;
      case 'factory_paused':
        return { tone, icon, text: t('teamOrders.detail.queuedPaused', { name: leaderName }) };
      case 'worker_resting': {
        const rest = restWords(job, 'full');
        if (rest) return { tone, icon: <Clock3 />, text: rest };
        break;
      }
      case 'dependency_dropped':
        return {
          tone: 'warn',
          icon: <CircleAlert />,
          text: t('teamOrders.dropped.detail', { reason: dropped(job) }),
        };
      case 'open_files_limit':
        return {
          tone: 'warn',
          icon: <FileStack />,
          text: t('teamOrders.detail.waiting.open_files_limit'),
        };
      case 'role_empty':
      case 'needs_owner':
      case 'team_full':
      case 'area_locked':
        return { tone, icon, text: t(`teamOrders.detail.waiting.${reason}`) };
      case 'budget_reached':
        return {
          tone,
          icon: <Clock3 />,
          text: waiting?.until
            ? t('teamOrders.detail.waiting.budgetReachedUntil', {
                time: restartClock(waiting.until, format.locale),
              })
            : t('teamOrders.detail.waiting.budget_reached'),
        };
      case 'no_eligible_worker':
      case 'worker_unavailable':
      case 'rate_limited':
        return {
          tone: 'warn',
          icon: <CircleAlert />,
          text: t(`teamOrders.detail.waiting.${reason}`, { name: job.helperName }),
        };
      case 'workers_busy': {
        if (job.priority === 'urgent') {
          const yielding = (waiting?.jobs ?? [])
            .map((id) => byId.get(id))
            .filter((other): other is TeamJob => other !== undefined);
          return yielding.length > 0
            ? {
                tone,
                icon: <Zap />,
                text: tightenPunctuation(
                  t('teamOrders.urgentWait.preempting', { task: named(yielding) }),
                ),
              }
            : { tone, icon: <Zap />, text: t('teamOrders.urgentWait.allUrgent') };
        }
        if (isChanges) break;
        // The member it waits for: the one best at it, or the one it is pinned to.
        if (waiting?.worker) {
          return {
            tone,
            icon,
            text: waiting.until
              ? t('teamOrders.detail.waiting.memberBusyUntil', {
                  name: waiting.worker.name,
                  time: format.clock(waiting.until),
                })
              : t('teamOrders.detail.waiting.memberBusy', { name: waiting.worker.name }),
          };
        }
        // A task that keeps its worker (answered, tried again) waits for that one, by name.
        return hasWorker(job)
          ? {
              tone,
              icon,
              text: t('teamOrders.detail.waiting.workerBusy', { name: job.helperName }),
            }
          : { tone, icon, text: t('teamOrders.detail.waiting.workers_busy') };
      }
      default:
        unknownWaitReason(reason);
    }
    if (isChanges) {
      return {
        tone,
        icon,
        text: hasWorker(job)
          ? t('teamOrders.acceptance.changes', { name: job.helperName })
          : t('teamOrders.acceptance.changesReassigned'),
      };
    }
    return { tone, icon, text: t('teamOrders.detail.queuedNow') };
  };

  const status = statusOf();
  if (!status) return null;
  return (
    <p className={styles.status} data-tone={status.tone} data-slot="note" role="note">
      <span className={styles.icon} data-live={status.isLive || undefined} aria-hidden="true">
        {status.icon}
      </span>
      <span>{status.text}</span>
    </p>
  );
}
