import { useMemo } from 'react';
import { useIsSyncing } from '@/features/conversations/conversationSync';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useConversationOrigins, useInstanceBySlot, useInstances } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import type { SessionSummary } from './historyProtocol';

/** Where a conversation started, when that is not this tab's account. */
export type Origin =
  | { kind: 'computer' }
  | { kind: 'account'; view: InstanceView }
  /** An account this app no longer has. */
  | { kind: 'otherAccount' };

/** The daemon answers at most this many sessions at once (`MAX_ORIGIN_QUERY`). */
const MAX_ASKED = 1000;
const NONE: ReadonlyMap<string, Origin> = new Map();

/** The tab's account, and whether its conversations are the ones it shares right now. */
export function useTabSync(tabId: string): { own: InstanceView | undefined; isSyncing: boolean } {
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const own = useInstanceBySlot(slot ?? 0);
  return { own, isSyncing: useIsSyncing(own) };
}

/**
 * Where each listed conversation started, asked once for the whole list. Only while this
 * account's conversations are the shared ones: otherwise every one of them is its own.
 */
export function useOrigins(
  tabId: string,
  sessions: readonly SessionSummary[],
): ReadonlyMap<string, Origin> {
  const { own, isSyncing } = useTabSync(tabId);
  const { data: instances } = useInstances();
  const ids = useMemo(
    () => [...new Set(sessions.map((session) => session.id))].sort().slice(0, MAX_ASKED),
    [sessions],
  );
  const { data: answers } = useConversationOrigins(ids, isSyncing);
  return useMemo(() => {
    if (!isSyncing || !answers || !own) return NONE;
    const origins = new Map<string, Origin>();
    for (const [session, instance] of Object.entries(answers)) {
      if (instance === own.instance.id) continue;
      if (instance === null) {
        origins.set(session, { kind: 'computer' });
        continue;
      }
      const view = instances?.find((candidate) => candidate.instance.id === instance);
      origins.set(session, view ? { kind: 'account', view } : { kind: 'otherAccount' });
    }
    return origins;
  }, [isSyncing, answers, own, instances]);
}
