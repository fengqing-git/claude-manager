import { useCallback, useEffect, useSyncExternalStore } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { type TranscriptState, TranscriptStore } from '../live/transcriptStore';

const stores = new WeakMap<DaemonClient, TranscriptStore>();

/** One store for each connection to the daemon, shared by every view of a transcript. */
function storeFor(client: DaemonClient): TranscriptStore {
  let store = stores.get(client);
  if (!store) {
    store = new TranscriptStore((query) => client.call('crew.transcript', query));
    stores.set(client, store);
  }
  return store;
}

export interface TaskTranscript {
  state: TranscriptState | null;
  loadEarlier: () => void;
  retry: () => void;
}

/**
 * An agent's work on a task, read and kept current while it shows: the latest page first, then
 * what `crew.taskEvents` brings, gaps filled and earlier pages read on request.
 */
export function useTaskTranscript(task: string): TaskTranscript {
  const store = storeFor(useDaemon());
  useEffect(() => store.open(task), [store, task]);
  useDaemonEvents((event) => {
    if (event.event === 'crew.taskEvents' && event.data.job === task) store.receive(event.data);
    else if (event.event === 'snapshot') store.resync(task);
  });
  const read = useCallback(() => store.get(task) ?? null, [store, task]);
  const state = useSyncExternalStore(store.subscribe, read);
  const loadEarlier = useCallback(() => store.loadEarlier(task), [store, task]);
  const retry = useCallback(() => store.retry(task), [store, task]);
  return { state, loadEarlier, retry };
}
