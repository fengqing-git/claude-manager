import { useCallback, useRef, useState } from 'react';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { ArchiveStage } from '@/ipc/types';
import { StageClock } from '@/lib/stageClock';

export interface ArchiveProgressView {
  stage: ArchiveStage;
  /** Every stage of this operation, in order. */
  stages: ArchiveStage[];
  done: number;
  /** 0 while the stage's size is unknown. */
  total: number;
  /** Seconds left in this stage, once its pace has settled. */
  remaining: number | null;
}

/**
 * Names one archive operation, follows the daemon's `account.archive.progress` for it and
 * cancels it. `begin` returns the name to send with the request.
 */
export function useArchiveProgress(initial: ArchiveStage[]) {
  const client = useDaemon();
  const [operation, setOperation] = useState<string | null>(null);
  const [view, setView] = useState<ArchiveProgressView | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const asked = useRef(false);
  const clock = useRef(new StageClock());

  useDaemonEvents((event) => {
    if (event.event !== 'account.archive.progress' || event.data.operation !== operation) return;
    const { stage, stages, done, total } = event.data;
    const remaining = clock.current.update(stage, done, total, performance.now());
    setView({ stage, stages, done, total, remaining });
  });

  const begin = useCallback(() => {
    const name = crypto.randomUUID();
    clock.current = new StageClock();
    asked.current = false;
    setOperation(name);
    setCancelling(false);
    const [stage = 'preparing'] = initial;
    setView({ stage, stages: initial, done: 0, total: 0, remaining: null });
    return name;
  }, [initial]);

  /** Stops following; says whether the person had asked to cancel. */
  const end = useCallback(() => {
    const wasAsked = asked.current;
    asked.current = false;
    setOperation(null);
    setView(null);
    setCancelling(false);
    return wasAsked;
  }, []);

  const cancel = useCallback(async () => {
    if (!operation) return;
    asked.current = true;
    setCancelling(true);
    try {
      await client.call('account.archive.cancel', { operation });
    } catch {
      asked.current = false;
      setCancelling(false);
    }
  }, [client, operation]);

  return { view, begin, end, cancel, cancelling };
}
