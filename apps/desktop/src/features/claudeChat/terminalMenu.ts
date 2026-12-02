// A menu of Claude Code's own that the chat cannot show (`/mcp`'s, `/config`'s) can hold the
// terminal's keys, and its box then turns every message away. Esc closes such a menu and chooses
// nothing. Where a card, a question or a confirmation waits instead, Esc would deny or cancel it:
// the daemon never presses it there, and the person answers in the terminal.
import { useChatStore } from './chatStore';
import { tryDesktop } from './viewer/daemonCommands';

/**
 * `closed`: Esc went in (the daemon then sends the message it turned away again); `answerThere`:
 * what waits there is no menu, and the person answers it in the terminal; `gone`: no menu holds
 * it any more.
 */
export type CloseOutcome = 'closed' | 'answerThere' | 'gone' | 'failed';

export async function closeTerminalMenu(tabId: string): Promise<CloseOutcome> {
  if (!useChatStore.getState().chats[tabId]?.terminalMenu) return 'gone';
  const answer = await tryDesktop(tabId, 'menu', { kind: 'closeMenu' });
  if ('key' in answer) return 'closed';
  const { code, params } = answer.error;
  if (code === 'busy' && params?.reason === 'inTerminal') return 'answerThere';
  return code === 'not_found' ? 'gone' : 'failed';
}
