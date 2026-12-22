import { useEffect, useMemo } from 'react';
import { enginesOf, resolveEngine } from '@/features/engines/engineModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useClaudeModels, useInstanceById, useInstances } from '@/ipc/queries';
import type { ClaudeEngine, InstanceId, InstanceView } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { type ModelChoice, modelRows, NO_ROWS } from '../modelCatalog';

const engineOf = (view: InstanceView | undefined, choice: ClaudeEngine | undefined) =>
  view ? resolveEngine(enginesOf(view.status), choice, view.instance.engine) : (choice ?? 'cli');

/** What an account's Claude Code offers with `choice`, or with the engine the account works with. */
export function useAccountModels(
  account: InstanceId | null | undefined,
  choice?: ClaudeEngine,
  options: { isEnabled?: boolean } = {},
) {
  const view = useInstanceById(account);
  const query = useClaudeModels(view?.instance.id, engineOf(view, choice), options);
  // A list nobody asked for is pending too: only one on its way is waited for.
  const { data, isLoading: isPending, refetch } = query;
  const rows = useMemo(() => (data ? modelRows(data.models) : NO_ROWS), [data]);
  return { rows, defaultModel: data?.defaultModel, isPending, refetch };
}

/** The account whose conversation a tab shows. */
function useTabAccount(tabId: string): InstanceId | undefined {
  const watched = useChatStore((state) => state.viewers[tabId]?.viewer.chat.instance);
  const slot = useTerminalStore((state) => state.tabs[tabId]?.slot);
  const { data: instances } = useInstances();
  return (
    watched ??
    (slot === undefined
      ? undefined
      : instances?.find((view) => view.instance.slot === slot)?.instance.id)
  );
}

/**
 * The models a conversation offers: as its own controls list them, else as its account's Claude
 * Code does with the engine it works with. While `isOpen`, its menu is on screen: the daemon is
 * asked, which reads an old list again behind its answer.
 */
export function useTabModels(tabId: string, isOpen = false): readonly ModelChoice[] {
  const own = useChatStore((state) => state.chats[tabId]?.modelChoices ?? NO_ROWS);
  const running = useChatStore((state) => state.chats[tabId]?.engine?.inUse);
  const chosen = useTerminalStore((state) => state.tabs[tabId]?.engine);
  const account = useTabAccount(tabId);
  const { rows, refetch } = useAccountModels(account, running ?? chosen, {
    isEnabled: isOpen || own.length === 0,
  });
  useEffect(() => {
    if (isOpen && account) void refetch({ cancelRefetch: false });
  }, [isOpen, account, refetch]);
  return own.length > 0 ? own : rows;
}
