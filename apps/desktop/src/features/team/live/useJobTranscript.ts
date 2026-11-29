import { useCallback, useEffect, useSyncExternalStore } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { TeamInput } from '@/ipc/types';
import { type TranscriptState, TranscriptStore } from './transcriptStore';

const stores = new WeakMap<DaemonClient, TranscriptStore>();

/** One store for each connection to the daemon, shared by every view of a transcript. */
export function transcriptStoreFor(client: DaemonClient): TranscriptStore {
  let store = stores.get(client);
  if (!store) {
    store = new TranscriptStore((query) => client.call('team.transcript', query));
    stores.set(client, store);
  }
  return store;
}

export interface JobTranscript {
  /** Null while it is not followed. */
  state: TranscriptState | null;
  /** How a message reaches the helper; null until the daemon has said. */
  input: TeamInput | null;
  loadEarlier: () => void;
  retry: () => void;
}

/**
 * A task's transcript, read and kept current while `enabled`: the latest page first, then what
 * `team.jobEvents` brings, gaps filled and earlier pages read on request.
 */
export function useJobTranscript(job: string, { enabled = true } = {}): JobTranscript {
  const store = transcriptStoreFor(useDaemon());
  useEffect(() => (enabled ? store.open(job) : undefined), [store, job, enabled]);
  useDaemonEvents((event) => {
    if (!enabled) return;
    if (event.event === 'team.jobEvents' && event.data.job === job) store.receive(event.data);
    else if (event.event === 'team.jobRemoved' && event.data.id === job) store.forget(job);
    else if (event.event === 'snapshot') store.resync(job);
  });
  const read = useCallback(
    () => (enabled ? (store.get(job) ?? null) : null),
    [store, job, enabled],
  );
  const state = useSyncExternalStore(store.subscribe, read);
  const loadEarlier = useCallback(() => store.loadEarlier(job), [store, job]);
  const retry = useCallback(() => store.retry(job), [store, job]);
  return { state, input: state?.input ?? null, loadEarlier, retry };
}
