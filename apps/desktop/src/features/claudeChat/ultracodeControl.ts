// Ultracode is `/effort ultracode`, whose outcome the CLI only draws on its terminal: the daemon
// reads it there, and a switch counts once the CLI's own words say so.
import { useChatStore } from './chatStore';
import * as daemon from './viewer/daemonChat';

export type UltracodeResult =
  | { status: 'done' }
  /** Another switch of this tab is under way; this one did nothing. */
  | { status: 'busy' }
  /** The CLI hasn't answered; the command is still queued and may yet take effect. */
  | { status: 'unconfirmed' }
  /** `refusal` is the CLI's sentence, when it gave one. */
  | { status: 'failed'; refusal: string | null };

/** Switches Ultracode for this tab's session and says only what the CLI confirmed. */
export function switchUltracode(tabId: string, isOn: boolean): Promise<UltracodeResult> {
  if (useChatStore.getState().chats[tabId]?.phase !== 'active') {
    return Promise.resolve({ status: 'failed', refusal: null });
  }
  return daemon.switchUltracode(tabId, isOn);
}
