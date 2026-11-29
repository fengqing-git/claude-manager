// For tests: chat tabs at work or waiting for an answer, as the chat view knows them.
import { useChatStore } from '@/features/claudeChat/chatStore';
import type { BridgeMessage, ChatEvent } from '@/features/claudeChat/protocol';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { resetUpdateBanner } from './UpdateBanner';
import { resetUpdateWait } from './updateWaitStore';

const event = (value: ChatEvent): BridgeMessage => ({ type: 'event', event: value });

export const START = event({ kind: 'turn_start', turn: 't' });
export const END = event({ kind: 'turn_end', turn: 't', reason: 'answer', detail: '' });

export function asking(id: string): BridgeMessage {
  return {
    type: 'permission',
    id,
    kind: 'permission',
    tool: 'Bash',
    input: {},
    canRemember: false,
  };
}

/** A ready chat tab of the account in `slot`, named by its first message, then `messages`. */
export function openChat(slot: number, title: string, ...messages: BridgeMessage[]): string {
  const terminal = useTerminalStore.getState();
  const tabId = terminal.openTab(slot, 'claude', '/Users/me/Developer/app', { chat: true });
  terminal.updateTab(tabId, { phase: 'ready' });
  const chats = useChatStore.getState();
  chats.begin(tabId);
  chats.activate(tabId, '2.1.325', null, null);
  chats.receive(tabId, event({ kind: 'user', text: title, origin: 'composer', images: 0 }));
  for (const message of messages) chats.receive(tabId, message);
  return tabId;
}

export function tell(tabId: string, ...messages: BridgeMessage[]): void {
  for (const message of messages) useChatStore.getState().receive(tabId, message);
}

/** Every tab and chat gone, nothing waiting: as a new launch of the app. */
export function forgetChats(): void {
  const terminal = useTerminalStore.getState();
  for (const tabId of Object.keys(terminal.tabs)) useChatStore.getState().remove(tabId);
  terminal.closeAll();
  resetUpdateWait();
  resetUpdateBanner();
}
