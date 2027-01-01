// One conversation with Antigravity in one place at a time, as the background service sees to it
// (docs/agy.md〈同一段對話只開在一個地方〉): what the app has open of it ends for the terminal that
// goes on with it, unless it works and nobody agreed, and may go on once that terminal is over.
import { apiError } from '../errors';
import type { ApiError } from '../types';
import type { MockChatHosts } from './chatHosts';
import type { MockTabChats } from './chats/tabChats';

/** Null for any other command; else why it is not opened, or what to do once it is over. */
export type TakeForTerminal = (
  argv: readonly string[] | null,
  stopsWork: boolean,
) => { error: ApiError } | { giveBack: () => void } | null;

export function agyInTerminal(
  tabs: () => MockTabChats,
  hosts: () => MockChatHosts,
): TakeForTerminal {
  const open = new Set<string>();
  const refused = (place: string, params: Record<string, string> = {}) => ({
    error: apiError('conversation_in_use', 'the conversation is open', {
      place,
      provider: 'Antigravity',
      ...params,
    }),
  });
  return (argv, stopsWork) => {
    const [command, flag, session] = argv ?? [];
    if (command !== 'agy' || flag !== '--conversation' || !session) return null;
    if (open.has(session)) return refused('terminal');
    const chat = tabs()
      .all()
      .find((tab) => tab.chat.session === session);
    if (chat && (chat.turn !== null || chat.asking !== null) && !stopsWork) {
      return refused('linux', { atWork: 'true' });
    }
    open.add(session);
    if (chat) hosts().end(chat.host);
    hosts().wentToTerminal(session);
    return {
      giveBack: () => {
        open.delete(session);
        hosts().backFromTerminal(session);
      },
    };
  };
}
