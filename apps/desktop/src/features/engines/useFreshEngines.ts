import { useEffect, useRef } from 'react';
import { hasClaude } from '@/features/codexAccount/codexModel';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceId, InstanceView } from '@/ipc/types';
import { usePageActive } from '@/lib/pageVisibility';

/** Nothing tells of a sign-in made in a terminal or a settings file: it is found by looking. */
const READ_EVERY_MS = 60_000;
/** A window that was away for less than this has nothing to catch up on. */
const NEW_FOR_MS = 5_000;

/** Whether its Claude's sign-ins can be read: that takes the account's Linux. */
export function canReadEngines(view: InstanceView): boolean {
  return view.status.state.kind === 'running' && hasClaude(view);
}

/**
 * Has what `view`'s Claude is signed in with read anew while the window is in front: at once, and
 * every minute from then on. It takes one account and never a list: each reading runs a program in
 * its Linux. The daemon tells of what changed with the account's status.
 */
export function useFreshEngines(view: InstanceView | null): void {
  const client = useDaemon();
  const isInFront = usePageActive();
  const looked = isInFront && view !== null && canReadEngines(view) ? view.instance.id : null;
  const readAt = useRef(new Map<InstanceId, number>());
  useEffect(() => {
    if (looked === null) return;
    const read = () => {
      readAt.current.set(looked, Date.now());
      // What was read last stays.
      client.call('engine.refresh', { instance: looked }).catch(() => {});
    };
    if (Date.now() - (readAt.current.get(looked) ?? 0) > NEW_FOR_MS) read();
    const timer = window.setInterval(read, READ_EVERY_MS);
    return () => window.clearInterval(timer);
  }, [client, looked]);
}
