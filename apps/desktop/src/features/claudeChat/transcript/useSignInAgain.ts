import { useContext, useEffect, useState } from 'react';
import { useDialogs } from '@/app/dialogs';
import { enginesOf, needOf, resolveEngine } from '@/features/engines/engineModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstanceBySlot } from '@/ipc/queries';
import type { ClaudeEngines } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { signInRequest } from '../engine/keyInUse';
import { ReadOnlyContext } from '../stopped/readOnly';

export interface SignInAgain {
  /** Nothing goes on before somebody signs in. */
  isNeeded: boolean;
  /** The conversation can go on with the sign-in there is now. */
  isReady: boolean;
  signIn: () => void;
}

/**
 * Signing in again right where a turn failed for it. A running Claude Code takes up the new
 * sign-in with its next message, so the conversation is not started again and what it runs in the
 * background goes on. Null where nothing can be offered: the conversation is only read here, or it
 * is no tab's. `isLast` is false for a failure that more was said after.
 */
export function useSignInAgain(tabId: string | undefined, isLast: boolean): SignInAgain | null {
  const client = useDaemon();
  const dialogs = useDialogs();
  const isReadOnly = useContext(ReadOnlyContext);
  const tab = useTerminalStore((state) => (tabId ? state.tabs[tabId] : undefined));
  const inUse = useChatStore((state) => (tabId ? state.chats[tabId]?.engine?.inUse : undefined));
  const view = useInstanceBySlot(tab?.slot ?? -1);
  const [read, setRead] = useState<ClaudeEngines | null>(null);
  const [wasNeeded, setWasNeeded] = useState(false);
  const instance = isReadOnly ? undefined : view?.instance.id;
  const engines = view && enginesOf(view.status);
  const engine = engines && (inUse ?? resolveEngine(engines, tab?.engine, view.instance.engine));
  const isNeeded = Boolean(engines && engine && needOf(engines, engine));

  // What is known of the sign-in may be older than the failure.
  useEffect(() => {
    if (!instance || !isLast) return;
    let isCurrent = true;
    client
      .call('engine.refresh', { instance })
      .then((found) => {
        if (isCurrent) setRead(found);
      })
      .catch(() => {});
    return () => {
      isCurrent = false;
    };
  }, [client, instance, isLast]);
  useEffect(() => {
    if (isNeeded) setWasNeeded(true);
  }, [isNeeded]);

  if (!instance || !engines || !engine) return null;
  const isFound = !isLast || wasNeeded || (read !== null && needOf(read, engine) === null);
  return {
    isNeeded,
    isReady: !isNeeded && isFound,
    signIn: () => dialogs.open(signInRequest(engines, engine, instance)),
  };
}
