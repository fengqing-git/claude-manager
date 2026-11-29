import { useEffect, useRef, useState } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { OpenConversation } from '@/ipc/types';
import { folders } from '../bridgeRegistry';
import { runningHostOf } from '../viewer/daemonJoin';
import { continueSession, tabHolding } from './historyActions';
import type { SessionSummary } from './historyProtocol';

/** A slow answer must not hold continuing up: past this, the session is taken up as before. */
const CHECK_TIMEOUT_MS = 4000;

/**
 * Where the session is open, or nothing when that can't be said: the check never blocks. One the
 * background service's runner runs is open nowhere to ask about: the tab joins that runner, and
 * no second `claude` starts (`viewer/daemonJoin.ts`).
 */
export async function openPlaces(
  client: Pick<DaemonClient, 'call'>,
  session: string,
  instance?: string,
): Promise<readonly OpenConversation[]> {
  let timer: number | undefined;
  const timeout = new Promise<OpenConversation[]>((resolve) => {
    timer = window.setTimeout(() => resolve([]), CHECK_TIMEOUT_MS);
  });
  const asked = async () => {
    if (await runningHostOf(client, session, instance)) return [];
    return client.call('conversations.inUse', { session });
  };
  try {
    return await Promise.race([asked(), timeout]);
  } catch {
    return [];
  } finally {
    window.clearTimeout(timer);
  }
}

/**
 * Continues the previewed session, asking first when it is open somewhere this app's tabs are
 * not: in another account's Linux, or in this computer's own Claude Code.
 */
export function useContinueSession(tabId: string, session: SessionSummary) {
  const client = useDaemon();
  const [places, setPlaces] = useState<readonly OpenConversation[] | null>(null);
  const [isChecking, setChecking] = useState(false);
  // An answer for a session no longer shown, or after the bar has gone, starts nothing.
  const shown = useRef<string | null>(session.id);
  useEffect(() => {
    shown.current = session.id;
    return () => {
      shown.current = null;
    };
  }, [session.id]);

  const request = async () => {
    if (isChecking) return;
    if (tabHolding(tabId, session.id)) {
      continueSession(tabId, session);
      return;
    }
    setChecking(true);
    const open = await openPlaces(client, session.id, folders.get(tabId)?.instance);
    setChecking(false);
    if (shown.current !== session.id) return;
    if (open.length === 0) continueSession(tabId, session);
    else setPlaces(open);
  };

  return {
    request: () => void request(),
    isChecking,
    /** Where it is open, while the person decides; null otherwise. */
    places,
    fork: () => {
      setPlaces(null);
      continueSession(tabId, session, { fork: true });
    },
    takeOver: () => {
      setPlaces(null);
      continueSession(tabId, session);
    },
    dismiss: () => setPlaces(null),
  };
}
