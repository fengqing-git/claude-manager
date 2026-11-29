import { useEffect } from 'react';
import { useChatStore } from './chatStore';
import { followUltracode } from './ultracodeControl';

/** Keeps a tab's Ultracode state with what the CLI did while no switch was waiting to hear. */
export function useUltracodeFollow(tabId: string): void {
  const reply = useChatStore((state) => state.chats[tabId]?.ultracodeReply ?? null);
  useEffect(() => {
    if (reply && !reply.isAwaited) void followUltracode(tabId, reply);
  }, [tabId, reply]);
}
