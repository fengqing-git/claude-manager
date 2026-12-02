// For tests: chat tabs at work or waiting for an answer, as the chat view knows them.
import type { ChatState } from '@/features/claudeChat/chatModel';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { addItems, patchChat, showChat } from '@/features/claudeChat/chatTestKit';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { resetUpdateBanner } from './UpdateBanner';
import { resetUpdateWait } from './updateWaitStore';

/** Something the daemon tells a tab's viewer. */
type Told = (tabId: string) => void;

/** A turn starts. */
export const START: Told = (tabId) => patchChat(tabId, { isRunning: true, turnStartedAt: 1 });
/** The turn ends. */
export const END: Told = (tabId) => patchChat(tabId, { isRunning: false, turnStartedAt: null });

/** Claude asks for permission, and waits for the answer. */
export function asking(id: string): Told {
  return (tabId) =>
    addItems(tabId, {
      kind: 'request',
      id: `request-${id}`,
      request: 'permission',
      tool: 'Bash',
      input: {},
      canRemember: false,
      state: 'pending',
      summary: '',
      suggestions: [],
    });
}

/** A ready chat tab of the account in `slot`, named by its first message, then `told`. */
export function openChat(slot: number, title: string, ...told: Told[]): string {
  const terminal = useTerminalStore.getState();
  const tabId = terminal.openTab(slot, 'claude', '/Users/me/Developer/app', { chat: true });
  terminal.updateTab(tabId, { phase: 'ready' });
  showChat(tabId, { title } satisfies Partial<ChatState>);
  addItems(tabId, { kind: 'user', id: 'user-1', text: title, images: [] });
  tell(tabId, ...told);
  return tabId;
}

export function tell(tabId: string, ...told: Told[]): void {
  for (const each of told) each(tabId);
}

/** Every tab and chat gone, nothing waiting: as a new launch of the app. */
export function forgetChats(): void {
  const terminal = useTerminalStore.getState();
  for (const tabId of Object.keys(terminal.tabs)) useChatStore.getState().remove(tabId);
  terminal.closeAll();
  resetUpdateWait();
  resetUpdateBanner();
}
