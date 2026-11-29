import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useMemo, useSyncExternalStore } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { TeamAcceptance, TeamAcceptanceState } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import type { BoardContext } from '../boardModel';
import { watchedConversations } from '../notify/watching';
import { isRunning, useLeaders } from './useLeaders';

const ACCEPTANCES = ['teamAcceptances'] as const;

/** A background review that stopped short and leaves the verdict to the person. */
export function isStopped(state: TeamAcceptanceState): boolean {
  switch (state) {
    case 'held':
    case 'failed':
      return true;
    case 'running':
    case 'done':
    case 'cleared':
      return false;
    default:
      return unknownAcceptance(state);
  }
}

function unknownAcceptance(state: never): boolean {
  if (import.meta.env.DEV) throw new Error(`Unknown background review state ${String(state)}`);
  return false;
}

/** Background acceptance runs, one per conversation, kept current by `team.acceptance`. */
export function useAcceptances(): readonly TeamAcceptance[] {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const { data } = useQuery({
    queryKey: ACCEPTANCES,
    queryFn: () => client.call('team.acceptances', null),
  });
  useDaemonEvents((event) => {
    if (event.event === 'snapshot') void queryClient.invalidateQueries({ queryKey: ACCEPTANCES });
    if (event.event !== 'team.acceptance') return;
    const run = event.data;
    // A cleared hold is gone at once: nothing about it needs the person any more.
    queryClient.setQueryData<TeamAcceptance[]>(ACCEPTANCES, (list) => [
      ...(list ?? []).filter((other) => other.conversation !== run.conversation),
      ...(run.state === 'cleared' ? [] : [run]),
    ]);
  });
  return data ?? [];
}

function subscribeToTabsAndChats(listener: () => void): () => void {
  const stopTabs = useTerminalStore.subscribe(listener);
  const stopChats = useChatStore.subscribe(listener);
  return () => {
    stopTabs();
    stopChats();
  };
}

const openKey = () => watchedConversations().join('\n');

/**
 * The conversations open in this window's tabs, as the daemon is told. Chats change with every
 * token; only a change in which conversations are open reaches the reader.
 */
function useOpenConversations(): ReadonlySet<string> {
  const key = useSyncExternalStore(subscribeToTabsAndChats, openKey);
  return useMemo(() => new Set(key ? key.split('\n') : []), [key]);
}

/** What says whether a task waits on the person, beyond the task itself. */
export function useBoardContext(): BoardContext {
  const leaders = useLeaders();
  const acceptances = useAcceptances();
  const openConversations = useOpenConversations();
  const paused = leaders
    .filter((leader) => !isRunning(leader.settings))
    .map((leader) => leader.view.instance.id)
    .join('\n');
  const stopped = useMemo(
    () =>
      new Map(
        acceptances.filter((run) => isStopped(run.state)).map((run) => [run.conversation, run]),
      ),
    [acceptances],
  );
  const now = useNow(60_000);
  return useMemo(
    () => ({
      pausedLeaders: new Set(paused ? paused.split('\n') : []),
      openConversations,
      stoppedReviews: stopped,
      now,
    }),
    [paused, stopped, openConversations, now],
  );
}
