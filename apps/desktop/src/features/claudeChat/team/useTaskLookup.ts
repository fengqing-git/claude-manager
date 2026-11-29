import { useNavigate } from '@tanstack/react-router';
import { createContext, useCallback, useContext } from 'react';
import { taskNumber } from '@/features/team/orders/orderModel';
import { taskSearch } from '@/features/teams/taskLink';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstances, useTeamJobs } from '@/ipc/queries';
import type { InstanceId, TeamJob } from '@/ipc/types';

/** The conversation a team row is drawn in, for rows deep inside the chat's own components. */
export const TeamTabContext = createContext('');

/** The main account a conversation belongs to: its tasks are the ones its `T-0012` means. */
export function useTabLeader(tabId: string): InstanceId | null {
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const { data: instances } = useInstances();
  if (slot === undefined) return null;
  return instances?.find((view) => view.instance.slot === slot)?.instance.id ?? null;
}

/**
 * Finds a task by what a tool or message calls it: its short id, or its number among the
 * conversation's own main account's tasks (two main accounts both have a T-0001).
 */
export function findTask(
  jobs: readonly TeamJob[] | undefined,
  ref: string | null | undefined,
  leader: InstanceId | null,
): TeamJob | undefined {
  if (!jobs || !ref) return undefined;
  const byId = jobs.find((job) => job.id === ref);
  if (byId) return byId;
  const number = ref.toUpperCase();
  if (!number.startsWith('T-')) return undefined;
  const matches = jobs.filter((job) => job.number > 0 && taskNumber(job) === number);
  return matches.find((job) => job.leader === leader) ?? (leader ? undefined : matches[0]);
}

/** The live task behind a name in this conversation, as the task list has it now. */
export function useTaskLookup(
  tabId?: string,
): (ref: string | null | undefined) => TeamJob | undefined {
  const context = useContext(TeamTabContext);
  const leader = useTabLeader(tabId ?? context);
  const { data: jobs } = useTeamJobs();
  return useCallback((ref) => findTask(jobs, ref, leader), [jobs, leader]);
}

/** Opens a task on the 協作 page, where every T-number leads; or the page's task list. */
export function useOpenTask(): (job?: string) => void {
  const navigate = useNavigate();
  const { data: jobs } = useTeamJobs();
  return useCallback(
    (job) => {
      const found = job ? jobs?.find((one) => one.id === job) : undefined;
      void navigate({
        to: '/team',
        search: found ? taskSearch(found) : job ? { tab: 'board', job } : { tab: 'board' },
      });
    },
    [navigate, jobs],
  );
}
