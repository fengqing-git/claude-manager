import { Channel } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { ConnectionState, DaemonClient } from '../client';
import { apiError, DaemonError } from '../errors';
import { isProtocolMethod, type MethodName, type ParamsOf, type ResultOf } from '../methods';
import type { DaemonEvent } from '../types';
import { watchChat } from './chat';
import { tailLogs } from './logs';
import { type ShellConnectionState, shell } from './shell';
import { attachChatHost, attachSshTerminal, attachTerminal, startHeldTerminal } from './terminal';

const CONNECTION_EVENT = 'cm://connection';
const RETRY_MIN_MS = 200;
const RETRY_MAX_MS = 3_000;

function unknownMethod(method: string): DaemonError {
  return new DaemonError(apiError('invalid_request', `unknown method ${method}`));
}

/**
 * The background service as the desktop shell relays it: requests through `rpc`, events
 * through one Channel, terminals, chat viewers and logs through their own Channels.
 */
export function createTauriDaemon(): DaemonClient {
  const listeners = new Set<(event: DaemonEvent) => void>();
  const failedConsumers = new WeakSet<(event: DaemonEvent) => void>();
  const connectionListeners = new Set<(state: ConnectionState) => void>();
  let connection: ConnectionState = 'connecting';
  let feed: Channel<DaemonEvent> | null = null;
  let retry: ReturnType<typeof setTimeout> | null = null;
  let retryDelay = RETRY_MIN_MS;
  let receivedConnectionEvent = false;

  function clearRetry() {
    if (retry !== null) clearTimeout(retry);
    retry = null;
  }

  function scheduleFeed() {
    if (listeners.size === 0 || retry !== null || connection === 'incompatible') return;
    retry = setTimeout(() => {
      retry = null;
      startFeed();
    }, retryDelay);
    retryDelay = Math.min(retryDelay * 2, RETRY_MAX_MS);
  }

  function startFeed() {
    if (listeners.size === 0) return;
    clearRetry();
    const channel = new Channel<DaemonEvent>((event) => {
      if (feed !== channel) return;
      let failed = false;
      for (const listener of [...listeners]) {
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
      if (failed) scheduleFeed();
      else if (event.event === 'snapshot') retryDelay = RETRY_MIN_MS;
    });
    feed = channel;
    void shell.subscribe(channel).catch(() => {
      if (feed !== channel) return;
      feed = null;
      console.warn('Background service event subscription failed; retrying.');
      scheduleFeed();
    });
  }

  const setConnection = ({ state }: ShellConnectionState) => {
    if (state === connection) return;
    connection = state;
    if (state === 'connected') {
      retryDelay = RETRY_MIN_MS;
      // An initial subscription already waits for the native link's first snapshot.
      if (feed === null) startFeed();
    } else {
      clearRetry();
      feed = null;
    }
    for (const listener of [...connectionListeners]) {
      try {
        listener(state);
      } catch {
        console.warn('Background service connection consumer failed.');
      }
    }
  };
  // The state is read only once the listener is in place. Read at the same time, a change
  // landing between the read and the listener's registration was lost, and the window kept
  // saying it was connecting for good.
  void listen<ShellConnectionState>(CONNECTION_EVENT, ({ payload }) => {
    receivedConnectionEvent = true;
    setConnection(payload);
  })
    .then(() => shell.connectionState())
    .then(
      (state) => {
        if (!receivedConnectionEvent) setConnection(state);
      },
      () => {},
    );

  return {
    async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
      if (!isProtocolMethod(method)) throw unknownMethod(method);
      return (await shell.rpc(method, params)) as ResultOf<M>;
    },
    subscribe(listener) {
      listeners.add(listener);
      if (listeners.size === 1) {
        retryDelay = RETRY_MIN_MS;
        startFeed();
      }
      return () => {
        listeners.delete(listener);
        failedConsumers.delete(listener);
        if (listeners.size === 0) {
          feed = null;
          clearRetry();
        }
      };
    },
    onConnectionChange(listener) {
      connectionListeners.add(listener);
      return () => connectionListeners.delete(listener);
    },
    connectionState: () => connection,
    attachTerminal,
    attachSshTerminal,
    startHeldTerminal,
    attachChatHost,
    watchChat,
    tailLogs,
  };
}
