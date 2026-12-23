import { useEffect, useRef, useState } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { OpenConversation } from '@/ipc/types';
import { folderOf } from '../chatTabs';
import { runningHostOf } from '../viewer/daemonJoin';
import { continueSession, type TakeUpChoice, tabHolding } from './historyActions';
import type { SessionSummary } from './historyProtocol';
import type { OpenPlace } from './InUseDialog';

/** A slow answer must not hold continuing up. */
const CHECK_TIMEOUT_MS = 4000;

/** The place, with the way to it when it is another account than `here`, the one that asks. */
function withWayThere(place: OpenConversation, session: string, here?: string): OpenPlace {
  const { instance, desktop } = place;
  if (instance === undefined || desktop || here === undefined || instance === here) return place;
  return { ...place, chat: { instance, session } };
}

/**
 * Where the session is open; null when that can't be said in time. One the background service's
 * runner runs is open nowhere to ask about: the tab joins that runner, and no second `claude`
 * starts (`viewer/daemonJoin.ts`).
 */
export async function findOpenPlaces(
  client: Pick<DaemonClient, 'call'>,
  session: string,
  instance?: string,
): Promise<readonly OpenPlace[] | null> {
  let timer: number | undefined;
  const timeout = new Promise<null>((resolve) => {
    timer = window.setTimeout(() => resolve(null), CHECK_TIMEOUT_MS);
  });
  const asked = async () => {
    if (await runningHostOf(client, session, instance)) return [];
    const places = await client.call('conversations.inUse', { session });
    return places.map((place) => withWayThere(place, session, instance));
  };
  try {
    return await Promise.race([asked(), timeout]);
  } catch {
    return null;
  } finally {
    window.clearTimeout(timer);
  }
}

/**
 * As `findOpenPlaces`, but nowhere when that can't be said: the check never blocks. The background
 * service looks for a Claude Desktop itself as it starts the session.
 */
export async function openPlaces(
  client: Pick<DaemonClient, 'call'>,
  session: string,
  instance?: string,
): Promise<readonly OpenPlace[]> {
  return (await findOpenPlaces(client, session, instance)) ?? [];
}

/**
 * Takes a saved session up from a tab, asking first when it is open somewhere this app's tabs are
 * not: in another account's Linux, in a Claude Desktop, or in this computer's own Claude Code.
 */
export function useAskedTakeUp(
  tabId: string,
  session: string | null,
  takeUp: (choice: TakeUpChoice) => void,
) {
  const client = useDaemon();
  const [places, setPlaces] = useState<readonly OpenPlace[] | null>(null);
  const [isChecking, setChecking] = useState(false);
  // An answer for a session no longer shown, or after what asked has gone, starts nothing.
  const shown = useRef(session);
  useEffect(() => {
    shown.current = session;
    return () => {
      shown.current = null;
    };
  }, [session]);

  const request = async () => {
    if (isChecking) return;
    if (session === null || tabHolding(tabId, session)) {
      takeUp({});
      return;
    }
    setChecking(true);
    const open = await openPlaces(client, session, folderOf(tabId)?.instance);
    setChecking(false);
    if (shown.current !== session) return;
    if (open.length === 0) takeUp({});
    else setPlaces(open);
  };
  const decide = (choice: TakeUpChoice) => () => {
    setPlaces(null);
    takeUp(choice);
  };

  return {
    request: () => void request(),
    isChecking,
    /** Where it is open, while the person decides; null otherwise. */
    places,
    fork: decide({ fork: true }),
    takeOver: decide({ takesOver: true }),
    dismiss: () => setPlaces(null),
  };
}

/** Continues the previewed session, asking first when it is open somewhere else. */
export function useContinueSession(tabId: string, session: SessionSummary) {
  return useAskedTakeUp(tabId, session.id, (choice) => continueSession(tabId, session, choice));
}
