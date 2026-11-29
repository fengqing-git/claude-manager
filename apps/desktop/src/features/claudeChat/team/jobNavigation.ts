import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { openTerminalTab } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstances } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { leaveHandover } from '../branch/handover';
import { useChatStore } from '../chatStore';
import { tabHoldingJob } from './leaderCard';

const WORKTREES = '/.claude/worktrees/';

/** The repository a worktree belongs to: worktrees live in its `.claude/worktrees`. */
export function repositoryOf(worktree: string): string {
  const at = worktree.lastIndexOf(WORKTREES);
  return at > 0 ? worktree.slice(0, at) : worktree;
}

/** The leader's tab to ask in: the one that handed the task over, else any chat it has open. */
export function leaderTab(slot: number, job: string): string | null {
  const held = tabHoldingJob(slot, job);
  if (held) return held;
  const { order, tabs, active } = useTerminalStore.getState();
  const chats = (order[slot] ?? []).filter((id) => tabs[id]?.chat);
  const current = active[slot];
  return (current && chats.includes(current) ? current : chats[0]) ?? null;
}

/** Ways on from a finished task that open other places. */
export function useJobNavigation() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { data: instances } = useInstances();
  const find = useCallback(
    (id: string) => instances?.find((view) => view.instance.id === id),
    [instances],
  );

  /** Opens the helper's own conversation of the task in a tab of the helper, to carry on there. */
  const takeOver = useCallback(
    (job: TeamJob) => {
      const helper = job.helper ? find(job.helper) : undefined;
      if (!helper || !job.session) return;
      const { slot } = helper.instance;
      openTerminalTab(slot, 'claude', job.worktree, { chat: true, resume: job.session });
      void navigate({ to: '/accounts/$slot', params: { slot } });
    },
    [find, navigate],
  );

  /** Puts a suggested review request in the leader's message box; the person sends it. */
  const askToReview = useCallback(
    (job: TeamJob) => {
      const leader = find(job.leader);
      if (!leader) return;
      const { slot } = leader.instance;
      const text = t('team.next.reviewPrompt', {
        helper: job.helperName,
        branch: job.branch,
        title: job.title,
      });
      const tab =
        leaderTab(slot, job.id) ??
        openTerminalTab(slot, 'claude', repositoryOf(job.worktree), { chat: true });
      useTerminalStore.getState().activateTab(slot, tab);
      useChatStore.getState().showPane(tab, 'chat');
      leaveHandover(tab, { text, saved: null, waiting: [] });
      void navigate({ to: '/accounts/$slot', params: { slot } });
    },
    [find, navigate, t],
  );

  return { takeOver, askToReview };
}
