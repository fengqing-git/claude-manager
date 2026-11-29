import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import { create } from 'zustand';
import { taskSearch } from '@/features/teams/taskLink';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstances } from '@/ipc/queries';
import type { TeamJob } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { jobOfCall } from './cardModel';
import { isDelegateTool } from './teamTools';

interface CardReveal {
  /** The task whose card was asked for, and a count so asking twice brings it back again. */
  job: string | null;
  serial: number;
  reveal(job: string): void;
}

/** A request to bring a task card into view, taken up by the card once it is on screen. */
export const useCardReveal = create<CardReveal>()((set) => ({
  job: null,
  serial: 0,
  reveal: (job) => set((state) => ({ job, serial: state.serial + 1 })),
}));

/** The leader's tab whose conversation handed `job` over; null when no open tab did. */
export function tabHoldingJob(slot: number, job: string): string | null {
  const ids = useTerminalStore.getState().order[slot] ?? [];
  const { chats } = useChatStore.getState();
  return (
    ids.find((id) =>
      chats[id]?.items.some(
        (item) => item.kind === 'tool' && isDelegateTool(item.tool) && jobOfCall(item) === job,
      ),
    ) ?? null
  );
}

/**
 * Goes to the account that handed the task over: to the tab and card where it did, when that
 * conversation is still open, else to the account itself. A task handed out in 桌面版 has no
 * card in this window: its details on the 協作 page show it instead.
 */
export function useShowLeaderCard(): (job: TeamJob) => void {
  const navigate = useNavigate();
  const { data: instances } = useInstances();
  return useCallback(
    (job) => {
      const leader = instances?.find((view) => view.instance.id === job.leader);
      if (!leader) return;
      const { slot } = leader.instance;
      const tab = tabHoldingJob(slot, job.id);
      if (!tab && job.fromDesktop) {
        void navigate({ to: '/team', search: taskSearch(job) });
        return;
      }
      if (tab) {
        useTerminalStore.getState().activateTab(slot, tab);
        useChatStore.getState().showPane(tab, 'chat');
        useCardReveal.getState().reveal(job.id);
      }
      void navigate({ to: '/accounts/$slot', params: { slot } });
    },
    [instances, navigate],
  );
}
