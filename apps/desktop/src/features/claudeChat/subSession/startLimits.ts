// How far one account's sub-sessions may go: how many are open at once, however they nest, and
// how many starts Claude asks for in a while, so a loop of Claude asking Claude stops early.
import { START_WINDOW_MS } from './subSessionModel';

const asked = new Map<number, number[]>();

/**
 * Notes a start asked for in the account; false, noting nothing, when it asked for `max` or more
 * lately.
 */
export function mayAskStart(slot: number, max: number, now = Date.now()): boolean {
  const recent = (asked.get(slot) ?? []).filter((at) => now - at < START_WINDOW_MS);
  if (recent.length >= max) {
    asked.set(slot, recent);
    return false;
  }
  asked.set(slot, [...recent, now]);
  return true;
}

/** Forgets the starts every account asked for. */
export function forgetStartsAsked(): void {
  asked.clear();
}
