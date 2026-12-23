// What waits in a conversation until the person sends it, and the button that does.
import type { ChatState, QueuedPrompt } from '../chatModel';
import { limitKeeping } from '../limit/limitModel';

/** By its name under `chat.queue`, as the list of what waits shows it. */
export type SendButton = 'sendNow' | 'retry';

/** Whether one of them did not go in and waits for the person; a command may stand before it. */
export function hasUnsent(waiting: readonly QueuedPrompt[]): boolean {
  return waiting.some((entry) => entry.state === 'failed');
}

/** The button that sends what waits; null when that goes by itself, as once 「繼續」 is pressed. */
export function sendButtonOf(chat: ChatState | undefined): SendButton | null {
  if (limitKeeping(chat)) return 'sendNow';
  return chat && hasUnsent(chat.waiting) ? 'retry' : null;
}
