import { useContext, useEffect, useState } from 'react';
import { useDialogs } from '@/app/dialogs';
import { AGY, agyProblem, agyStage, agyStatusOf, isSignedIn } from '@/features/agyAccount/agyModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstanceBySlot } from '@/ipc/queries';
import { ReadOnlyContext } from '../stopped/readOnly';
import type { SignInAgain } from './useSignInAgain';

export interface AgySignInAgain extends SignInAgain {
  /** Another key in place of the one it goes on with, unless that was put in right here. */
  replaceKey: (() => void) | null;
}

/**
 * `useSignInAgain` with Antigravity, whose sign-in is the account's own: for all its conversations
 * at once, and with a key as well as with somebody's name.
 */
export function useAgySignInAgain(
  tabId: string | undefined,
  isLast: boolean,
): AgySignInAgain | null {
  const client = useDaemon();
  const dialogs = useDialogs();
  const isReadOnly = useContext(ReadOnlyContext);
  const slot = useTerminalStore((state) => (tabId ? state.tabs[tabId]?.slot : undefined));
  const view = useInstanceBySlot(slot ?? -1);
  /** What a look at the sign-in since the failure came to: `failed` leaves what is known in doubt. */
  const [look, setLook] = useState<'read' | 'failed' | null>(null);
  const [isDone, setDone] = useState(false);
  const instance = isReadOnly ? undefined : view?.instance.id;

  // What is known of the sign-in may be older than the failure.
  useEffect(() => {
    if (!instance || !isLast) return;
    let isCurrent = true;
    client.call('provider.refresh', { instance, provider: AGY }).then(
      () => isCurrent && setLook('read'),
      () => isCurrent && setLook('failed'),
    );
    return () => {
      isCurrent = false;
    };
  }, [client, instance, isLast]);

  if (!instance || !view) return null;
  const isKeyRefused = agyProblem(view)?.kind === 'keyRefused';
  const isIn = isSignedIn(agyStage(view)) && !isKeyRefused;
  const signIn = (way?: 'key') =>
    dialogs.open({
      kind: 'agySignIn',
      instanceId: instance,
      ...(way ? { way } : {}),
      onDone: () => {
        setLook('read');
        setDone(true);
      },
    });
  const hasKey = agyStatusOf(view).signIn.kind === 'apiKey';
  return {
    isNeeded: isIn ? isLast && look === 'failed' : look !== null || !isLast || isKeyRefused,
    isReady: isIn && (look === 'read' || !isLast),
    signIn: () => signIn(hasKey ? 'key' : undefined),
    replaceKey: isIn && hasKey && !isDone ? () => signIn('key') : null,
  };
}
