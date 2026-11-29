// The conversations this window shows, which the board reads to know whether a legacy task's
// conversation is on screen.
import { useChatStore } from '@/features/claudeChat/chatStore';
import { useTerminalStore } from '@/features/terminal/terminalStore';

/** The daemon's limit (`MAX_WATCHED_CONVERSATIONS`). */
const MAX_CONVERSATIONS = 256;

/** The conversations open in tabs that still run, in the chat view or the terminal. */
export function watchedConversations(): string[] {
  const { tabs } = useTerminalStore.getState();
  const { chats } = useChatStore.getState();
  const found = new Set<string>();
  for (const tab of Object.values(tabs)) {
    if (tab.kind !== 'claude' || tab.phase === 'exited' || tab.phase === 'failed') continue;
    const session = chats[tab.id]?.sessionId ?? (tab.fork ? undefined : tab.resume);
    if (session) found.add(session);
  }
  return [...found].sort().slice(0, MAX_CONVERSATIONS);
}
