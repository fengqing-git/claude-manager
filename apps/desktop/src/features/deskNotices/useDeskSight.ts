import { useQueryClient } from '@tanstack/react-query';
import { useRouter, useRouterState } from '@tanstack/react-router';
import { useCallback, useEffect, useMemo } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { crewShown, subscribeCrewShown } from '@/features/crew/attention/crewSight';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useConnection, useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView } from '@/ipc/types';
import { isPageInactive, subscribePageSight } from '@/lib/pageVisibility';
import { onScreen } from './sight';
import { SightReporter } from './sightReporter';

/** The main window's label in the shell. */
const MAIN = 'main';

/**
 * Keeps the daemon told which conversations, project and goal the person is looking at, so that
 * none of them gets a card in the notice window. Mounted once, in the main window. A linked window
 * tells nothing: whoever looks at it sits here, not at the computer it shows.
 */
export function useDeskSight(): void {
  const client = useDaemon();
  const cache = useQueryClient();
  const router = useRouter();
  const { connection } = useConnection();
  const isLinked = useLinkedWindow() !== null;
  const href = useRouterState({ select: (state) => state.location.href });
  const reporter = useMemo(
    () =>
      isLinked
        ? null
        : new SightReporter(MAIN, (sight) => client.call('deskNotice.setSight', sight)),
    [client, isLinked],
  );

  const look = useCallback(() => {
    if (!reporter) return;
    if (isPageInactive()) {
      reporter.show(null);
      return;
    }
    const { order, active, tabs } = useTerminalStore.getState();
    const { chats, viewers } = useChatStore.getState();
    const accounts = cache.getQueryData<InstanceView[]>(queryKeys.instances) ?? [];
    const kept = { order, active, tabs, chats, viewers, accounts, project: crewShown() };
    reporter.show(onScreen(router.state.location, kept));
  }, [reporter, cache, router]);

  useEffect(() => {
    if (!reporter) return;
    const stops = [
      subscribePageSight(look),
      subscribeCrewShown(look),
      useTerminalStore.subscribe(look),
      useChatStore.subscribe(look),
    ];
    return () => {
      for (const stop of stops) stop();
      reporter.show(null);
    };
  }, [reporter, look]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: another page shows something else.
  useEffect(() => {
    look();
  }, [look, href]);

  useEffect(() => {
    if (connection === 'connected') reporter?.connected();
    else reporter?.disconnected();
  }, [reporter, connection]);
  useDaemonEvents((event) => {
    if (event.event !== 'snapshot') return;
    // It may be the one that brings the accounts, by which a tab's conversation is told.
    look();
    reporter?.connected();
  });
}
