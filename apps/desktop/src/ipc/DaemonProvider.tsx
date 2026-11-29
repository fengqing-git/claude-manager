import { useQueryClient } from '@tanstack/react-query';
import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from 'react';
import type { ConnectionState, DaemonClient, HostBridge } from './client';
import { applyEvent } from './events';
import type { DaemonEvent } from './types';

interface DaemonContextValue {
  client: DaemonClient;
  host: HostBridge;
  connection: ConnectionState;
  /** The background service restarted after a crash and stopped every account. */
  recoveredFromCrash: boolean;
  dismissCrashNotice(): void;
  /** The app was updated: the background service restarted and stopped running accounts. */
  stoppedForUpdate: boolean;
  dismissUpdateNotice(): void;
  /** Receives every event after the cache has been updated. */
  onEvent(listener: (event: DaemonEvent) => void): () => void;
}

const DaemonContext = createContext<DaemonContextValue | null>(null);

export interface DaemonProviderProps {
  client: DaemonClient;
  host: HostBridge;
  children: ReactNode;
}

/** Keeps the query cache in step with daemon events and shares the client. */
export function DaemonProvider({ client, host, children }: DaemonProviderProps) {
  const queryClient = useQueryClient();
  // Read as an external store: React checks the state again once it listens, so a change that
  // lands between the first render and the subscription is not lost.
  const subscribeConnection = useCallback(
    (notify: () => void) => client.onConnectionChange(() => notify()),
    [client],
  );
  const readConnection = useCallback(() => client.connectionState(), [client]);
  const connection = useSyncExternalStore<ConnectionState>(subscribeConnection, readConnection);
  const [recoveredFromCrash, setRecoveredFromCrash] = useState(false);
  const [stoppedForUpdate, setStoppedForUpdate] = useState(false);
  const listeners = useRef(new Set<(event: DaemonEvent) => void>());

  useEffect(() => {
    let active = true;
    let generation = 0;
    let stop = () => {};
    let retry: ReturnType<typeof setTimeout> | null = null;
    let delay = 200;
    let cacheFailed = false;
    const failedConsumers = new WeakSet<(event: DaemonEvent) => void>();
    const recover = () => {
      if (!active || retry !== null) return;
      retry = setTimeout(() => {
        retry = null;
        start();
      }, delay);
      delay = Math.min(delay * 2, 3_000);
    };
    const start = () => {
      const current = ++generation;
      stop();
      try {
        stop = client.subscribe((event) => {
          if (!active || current !== generation) return;
          let failed = false;
          try {
            applyEvent(queryClient, event);
            cacheFailed = false;
          } catch {
            if (!cacheFailed) {
              cacheFailed = true;
              failed = true;
              console.warn('Background service cache update failed; refreshing its snapshot.');
            }
          }
          if (event.event === 'notice' && event.data.code === 'daemon_recovered') {
            setRecoveredFromCrash(true);
          }
          if (event.event === 'notice' && event.data.code === 'daemon_updated') {
            setStoppedForUpdate(true);
          }
          for (const listener of [...listeners.current]) {
            try {
              listener(event);
              failedConsumers.delete(listener);
            } catch {
              if (!failedConsumers.has(listener)) {
                failedConsumers.add(listener);
                failed = true;
                console.warn('Background service event consumer failed; refreshing its snapshot.');
              }
            }
          }
          if (failed) recover();
          else if (event.event === 'snapshot') delay = 200;
        });
      } catch {
        console.warn('Background service event subscription failed; retrying.');
        recover();
      }
    };
    start();
    return () => {
      active = false;
      generation += 1;
      if (retry !== null) clearTimeout(retry);
      stop();
    };
  }, [client, queryClient]);

  const value = useMemo<DaemonContextValue>(
    () => ({
      client,
      host,
      connection,
      recoveredFromCrash,
      dismissCrashNotice: () => setRecoveredFromCrash(false),
      stoppedForUpdate,
      dismissUpdateNotice: () => setStoppedForUpdate(false),
      onEvent(listener) {
        listeners.current.add(listener);
        return () => listeners.current.delete(listener);
      },
    }),
    [client, host, connection, recoveredFromCrash, stoppedForUpdate],
  );

  return <DaemonContext.Provider value={value}>{children}</DaemonContext.Provider>;
}

function useDaemonContext(): DaemonContextValue {
  const context = useContext(DaemonContext);
  if (!context) throw new Error('useDaemon must be used inside <DaemonProvider>');
  return context;
}

export function useDaemon(): DaemonClient {
  return useDaemonContext().client;
}

export function useHost(): HostBridge {
  return useDaemonContext().host;
}

export function useConnection() {
  const {
    connection,
    recoveredFromCrash,
    dismissCrashNotice,
    stoppedForUpdate,
    dismissUpdateNotice,
  } = useDaemonContext();
  return {
    connection,
    recoveredFromCrash,
    dismissCrashNotice,
    stoppedForUpdate,
    dismissUpdateNotice,
  };
}

/** Calls `listener` for every daemon event, after the cache reflects it. */
export function useDaemonEvents(listener: (event: DaemonEvent) => void): void {
  const { onEvent } = useDaemonContext();
  const latest = useRef(listener);
  latest.current = listener;
  useEffect(() => onEvent((event) => latest.current(event)), [onEvent]);
}
