import { useEffect, useRef, useState } from 'react';
import type { DaemonClient } from '@/ipc/client';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { CodexSignIn, InstanceId, InstanceView } from '@/ipc/types';
import { codexStatusOf, isOwnService } from './codexModel';
import type { CodexSignInFlow } from './useCodexSignIn';

/** Nobody waits for the answer longer than this before they can sign in. */
const LOOK_MS = 6000;

/** Who is signed in by now; null where that can't be read, or not in time. */
function look(client: DaemonClient, instance: InstanceId): Promise<CodexSignIn | null> {
  const answer = client
    .call('codex.refresh', { instance })
    .then(({ setup, signIn }) => (setup.kind === 'failed' ? null : signIn))
    .catch(() => null);
  const late = new Promise<null>((resolve) => {
    setTimeout(() => resolve(null), LOOK_MS);
  });
  return Promise.race([answer, late]);
}

/**
 * Whether there is nothing left to sign in for. A key that was there before is what somebody comes
 * to replace, and where nothing could be read, signing in finds out.
 */
function isSeenTo(now: CodexSignIn | null, before: CodexSignIn): boolean {
  if (isOwnService(now ?? before)) return true;
  if (now?.kind !== 'signedIn') return false;
  return !(now.isKey && before.kind === 'signedIn' && before.isKey);
}

export interface FirstLook {
  isLooking: boolean;
  /** Who turned out to be signed in, with nobody asked to; null: nobody. */
  found: CodexSignIn | null;
}

/**
 * Starts signing in as soon as `isOpen`, unless one is under way, once it is read that this is
 * still needed: somebody may have signed in inside the sandbox since, or have written a service
 * into Codex's settings.
 */
export function useFirstLook(
  view: InstanceView,
  isOpen: boolean,
  { step, start }: CodexSignInFlow,
): FirstLook {
  const client = useDaemon();
  const { id } = view.instance;
  const before = codexStatusOf(view).signIn;
  const isReadable = view.status.state.kind === 'running';
  const isRunning = step !== null;
  const [isLooking, setLooking] = useState(!isRunning);
  const [found, setFound] = useState<CodexSignIn | null>(null);

  // Closed, or signing in from elsewhere, before the answer came: nothing is to start any more.
  const isWanted = useRef(false);
  useEffect(() => {
    isWanted.current = isOpen && !isRunning;
    return () => {
      isWanted.current = false;
    };
  }, [isOpen, isRunning]);

  const isAsked = useRef(false);
  useEffect(() => {
    if (isAsked.current || !isOpen) return;
    isAsked.current = true;
    if (isRunning) return;
    const goOn = (now: CodexSignIn | null) => {
      setLooking(false);
      if (!isWanted.current) return;
      if (isSeenTo(now, before)) setFound(now ?? before);
      else start('browser');
    };
    if (isReadable) void look(client, id).then(goOn);
    else goOn(null);
  }, [client, id, before, isOpen, isReadable, isRunning, start]);

  return { isLooking, found };
}
