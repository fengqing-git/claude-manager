// A menu of Claude Code's own that the chat cannot show (`/mcp`'s, `/config`'s) can hold the
// terminal's keys, and its box then turns every message away. Esc closes such a menu and chooses
// nothing. Where a card, a question or a confirmation waits instead, Esc would deny or cancel it:
// the chat never presses it there, and the person answers in the terminal.
import { inputTerminal } from '@/features/terminal/terminalRegistry';
import type { ChatState } from './chatModel';
import { useChatStore } from './chatStore';
import { tryDesktop } from './viewer/daemonCommands';
import { isDaemonTab } from './viewer/engineSwitch';

/** What holds the terminal's keys when its box turned a message away, as the view knows it. */
export type TerminalHolder = 'card' | 'confirmation' | 'turn' | 'menu';

const ESCAPE = '\x1b';

export function holderOf(chat: ChatState): TerminalHolder {
  if (chat.attention !== null) return 'card';
  if (chat.items.some((item) => item.kind === 'request' && item.state === 'pending')) return 'card';
  if (chat.switchingModel !== null || chat.switchingEffort !== null) return 'confirmation';
  if (chat.modelRead === 'reading') return 'confirmation';
  // A dialog during a turn is a tool's permission prompt.
  if (chat.isRunning) return 'turn';
  return 'menu';
}

/**
 * The app's own engine heard the box refuse a message for a dialog: a menu holds the terminal
 * when nothing else can. The daemon's engine works this out itself.
 */
export function noteDialogRefusal(tabId: string): void {
  const store = useChatStore.getState();
  const chat = store.chats[tabId];
  if (chat && !isDaemonTab(tabId)) store.setTerminalMenu(tabId, holderOf(chat) === 'menu');
}

/** The box took a message: nothing holds the terminal. */
export function noteBoxFilled(tabId: string): void {
  if (!isDaemonTab(tabId)) useChatStore.getState().setTerminalMenu(tabId, false);
}

/**
 * `closed`: Esc went in (the daemon then sends the message it turned away again); `answerThere`:
 * what waits there is no menu, and the person answers it in the terminal; `gone`: no menu holds
 * it any more.
 */
export type CloseOutcome = 'closed' | 'answerThere' | 'gone' | 'failed';

export async function closeTerminalMenu(tabId: string): Promise<CloseOutcome> {
  const store = useChatStore.getState();
  const chat = store.chats[tabId];
  if (!chat?.terminalMenu) return 'gone';
  if (isDaemonTab(tabId)) {
    const answer = await tryDesktop(tabId, 'menu', { kind: 'closeMenu' });
    if ('key' in answer) return 'closed';
    const { code, params } = answer.error;
    if (code === 'busy' && params?.reason === 'inTerminal') return 'answerThere';
    return code === 'not_found' ? 'gone' : 'failed';
  }
  if (holderOf(chat) !== 'menu') {
    store.setTerminalMenu(tabId, false);
    return 'answerThere';
  }
  inputTerminal(tabId, ESCAPE);
  store.setTerminalMenu(tabId, false);
  return 'closed';
}
