import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { useDialogs } from '@/app/dialogs';
import { useConnection } from '@/ipc/DaemonProvider';
import { useAuthStatus } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { AuthStatus } from '@/ipc/types';

/** What the main window shows: a gate before the app, or the app itself. */
export type GateScreen = 'loading' | 'error' | 'signIn' | 'open';

/** What the daemon's snapshot fills; read again once someone signs in. */
const SNAPSHOT_KEYS: readonly string[] = [
  queryKeys.instances[0],
  queryKeys.proxies[0],
  queryKeys.folders[0],
  queryKeys.preferences[0],
  queryKeys.system[0],
  queryKeys.components[0],
  queryKeys.logins[0],
];

export function screenFor(status: AuthStatus | undefined, isError: boolean): GateScreen {
  if (!status) return isError ? 'error' : 'loading';
  switch (status.state) {
    case 'signedOut':
      return 'signIn';
    case 'signedIn':
      return 'open';
  }
}

/**
 * Signing in comes before anything else; once signed in, the app stays open, with or without
 * the server. The daemon decides; this follows its status and keeps the app's data fresh across
 * the gate.
 */
export function useAuthGate() {
  const query = useAuthStatus();
  const { connection } = useConnection();
  const queryClient = useQueryClient();
  const dialogs = useDialogs();
  const status = query.data;
  const screen = screenFor(status, query.isError);
  const { refetch } = query;

  // A status asked for before the background service answered is asked for again once it
  // connects. Only connecting asks: asking after each failure while connected clears the error,
  // and the gate flipped between its error and its spinner for as long as the status failed.
  const wasConnected = useRef(connection === 'connected');
  useEffect(() => {
    const before = wasConnected.current;
    wasConnected.current = connection === 'connected';
    if (connection === 'connected' && !before && query.isError) void refetch();
  }, [connection, query.isError, refetch]);

  // Nothing opened over the app stays open over the gate.
  useEffect(() => {
    if (screen !== 'open' && screen !== 'loading') dialogs.close();
  }, [screen, dialogs]);

  // Through the gate: accounts, proxies, and the rest may differ for this person.
  const previous = useRef(screen);
  useEffect(() => {
    const before = previous.current;
    previous.current = screen;
    if (screen !== 'open' || before === 'open' || before === 'loading') return;
    void queryClient.invalidateQueries({
      predicate: (entry) => SNAPSHOT_KEYS.includes(String(entry.queryKey[0])),
    });
  }, [screen, queryClient]);

  return { screen, status, error: query.error, retry: refetch, isRetrying: query.isFetching };
}

export type AuthGateState = ReturnType<typeof useAuthGate>;
