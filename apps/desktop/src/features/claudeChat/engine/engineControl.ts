// Which sign-in a conversation works with (docs/engines.md): switching goes on with the same
// conversation in a new `claude` once its turn is over, and what is started from a conversation
// takes its choice along.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ApiError, ClaudeEngine } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import * as daemon from '../viewer/daemonChat';

/** `taken`: it happens once the turn is over, which the conversation's `engine` tells. */
export type EngineSwitch = 'taken' | 'switching' | { error: ApiError };

/** Goes on with `engine`, or with the account's own again. */
export async function switchEngine(
  tabId: string,
  engine: ClaudeEngine | null,
): Promise<EngineSwitch> {
  if (useChatStore.getState().chats[tabId]?.engine?.isSwitching) return 'switching';
  const answer = await daemon.setEngine(tabId, engine);
  return 'error' in answer ? answer : 'taken';
}

/** The engine a conversation chose for itself, for a tab that goes on from it. */
export function engineOption(tabId: string): { engine?: ClaudeEngine } {
  const chat = useChatStore.getState().chats[tabId]?.engine;
  const choice = chat ? chat.choice : useTerminalStore.getState().tabs[tabId]?.engine;
  return choice ? { engine: choice } : {};
}
