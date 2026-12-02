// When a sub-session may start without a card. `person_asked` is only the model's word, and a
// conversation's own messages may come from the app (a sub-session's report, whose words a
// sub-session wrote) or from elsewhere (a schedule, another session), so the app keeps its own
// count: each message the person sent in a conversation lets one start of that message's turn go
// without a card. Any other message lets none, and a turn's end takes back what was not used.
import { hasLeadNote } from '../crew/leadNotes';
import { isNews } from '../crew/news';
import { REPORT_HEAD } from './subSessionModel';

/**
 * Where Claude Code says the person's own messages come from: Enter at its prompt (which the
 * app's message box also presses), or a Remote Control client.
 */
const TYPED = 'composer';
const REMOTE = 'bridge';

/** How long a delivery the app made waits to be heard back as the conversation's message. */
const RELAY_MS = 30_000;

/** Conversations whose current turn the person started, and that have not used it yet. */
const granted = new Set<string>();
const personListeners = new Set<(tabId: string) => void>();
/** When the app handed each conversation a message of its own that has not come back yet. */
const relays = new Map<string, number[]>();

function pendingRelays(tabId: string, now: number): number[] {
  return (relays.get(tabId) ?? []).filter((at) => now - at < RELAY_MS);
}

/** The app is about to hand the conversation a message that is not the person's. */
export function expectRelayed(tabId: string, now = Date.now()): void {
  relays.set(tabId, [...pendingRelays(tabId, now), now]);
}

/** That message did not go in after all. */
export function dropRelayed(tabId: string): void {
  const pending = relays.get(tabId) ?? [];
  if (pending.length <= 1) relays.delete(tabId);
  else relays.set(tabId, pending.slice(0, -1));
}

/**
 * A message reached the conversation, from where Claude Code says (`origin`): the person's, unless
 * it came from elsewhere or the app typed it in on another's behalf.
 */
export function notePrompt(tabId: string, text: string, origin: string, now = Date.now()): void {
  let isPerson = origin === TYPED || origin === REMOTE;
  // What the app types in comes back as typed: each delivery is that typed message, once.
  if (origin === TYPED) {
    const pending = pendingRelays(tabId, now);
    if (pending.length > 0) isPerson = false;
    if (pending.length > 1) relays.set(tabId, pending.slice(1));
    else relays.delete(tabId);
  }
  // The app's own words read the same however they came back.
  if (text.trimStart().startsWith(REPORT_HEAD) || isNews(text) || hasLeadNote(text)) {
    isPerson = false;
  }
  if (!isPerson) {
    granted.delete(tabId);
    return;
  }
  granted.add(tabId);
  for (const listener of personListeners) listener(tabId);
}

/** Hears each message the person sends in any conversation. */
export function onPersonPrompt(listener: (tabId: string) => void): () => void {
  personListeners.add(listener);
  return () => personListeners.delete(listener);
}

/** The turn ended: what the person's message allowed goes with it. */
export function noteTurnEnd(tabId: string): void {
  granted.delete(tabId);
}

/** Takes the one start without a card the person's message allows; false when there is none. */
export function takeConsent(tabId: string): boolean {
  return granted.delete(tabId);
}

export function forgetConsent(tabId: string): void {
  granted.delete(tabId);
  relays.delete(tabId);
}
