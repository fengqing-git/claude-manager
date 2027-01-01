import { useChatStore } from './chatStore';
import { usePaidByUse } from './engine/keyInUse';
import { usageAtLimit } from './usageLimits';

/**
 * Whether the plan the conversation works with has a limit reached. Paid by use there is no plan,
 * and a limit still told is of an account before.
 */
export function useAtLimit(tabId: string): boolean {
  const isReached = useChatStore((state) => usageAtLimit(state.chats[tabId]?.usage ?? null));
  return !usePaidByUse(tabId) && isReached;
}
