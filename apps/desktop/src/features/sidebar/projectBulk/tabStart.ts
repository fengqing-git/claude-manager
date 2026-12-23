// Whether a tab opened out of sight got its conversation going.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { refusedEngine } from '@/features/engines/engineRefusal';
import { chatHostOf, onHeldHostChange } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError } from '@/ipc/types';

export type StartOutcome =
  | { kind: 'opened' }
  /** It could not start, or its program ended at once; `error` when that says why. */
  | { kind: 'failed'; error: ApiError | null }
  /** The tab was closed meanwhile. */
  | { kind: 'gone' };

/** A program that runs, and whose chat says nothing this long, counts as open. */
export const QUIET_MS = 8_000;

/** `quiet`: its program runs, and its chat has not said so yet. */
function stateOf(tabId: string): StartOutcome | 'quiet' | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return { kind: 'gone' };
  // The tab is ready, and its chat there, from before the background service starts the program:
  // the account's sign-in may still keep that from starting.
  const program = chatHostOf(tabId)?.terminal?.state;
  if (program?.kind === 'failed' && refusedEngine(program.error)) {
    return { kind: 'failed', error: program.error };
  }
  if (tab.phase === 'failed' || tab.phase === 'exited') return { kind: 'failed', error: tab.error };
  if (tab.phase !== 'ready' || program?.kind === 'starting') return null;
  const phase = useChatStore.getState().chats[tabId]?.phase;
  return phase === undefined || phase === 'starting' ? 'quiet' : { kind: 'opened' };
}

export function tabStarted(tabId: string): Promise<StartOutcome> {
  return new Promise((resolve) => {
    let timer: number | undefined;
    const end = (outcome: StartOutcome) => {
      window.clearTimeout(timer);
      for (const stop of stops) stop();
      resolve(outcome);
    };
    const look = () => {
      const state = stateOf(tabId);
      if (state === null) return;
      if (state !== 'quiet') end(state);
      else timer ??= window.setTimeout(() => end({ kind: 'opened' }), QUIET_MS);
    };
    const stops = [
      useTerminalStore.subscribe(look),
      useChatStore.subscribe(look),
      onHeldHostChange((id) => {
        if (id === tabId) look();
      }),
    ];
    look();
  });
}
