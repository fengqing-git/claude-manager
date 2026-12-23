// What a `submit_failed` notice of this window's own is about, as its `detail`: what of the
// person's did not go, or why. Any other detail is the engine's own words.
import type { ApiError } from '@/gen/proto';

const WORDS = {
  stop: 'chat.notSent.stop',
  answer: 'chat.notSent.answer',
  disconnected: 'chat.notSent.disconnected',
  /** The connection dropped under the message, which may have gone all the same. */
  unsure: 'chat.notSent.unsure',
  /** A command the daemon could not tell of either, once the connection was back. */
  unsureStill: 'chat.notSent.unsureStill',
  /** It waited in the queue, and was taken back in another window or on a phone. */
  withdrawn: 'chat.notSent.withdrawn',
  /** What a button sent may have gone, or did not after all: nothing of it is in the box. */
  unsurePress: 'chat.notSent.unsurePress',
  pressAgain: 'chat.notSent.pressAgain',
  notReady: 'chat.notSent.notReady',
  switching: 'chat.notSent.switching',
  ended: 'chat.notSent.ended',
  accountStopped: 'chat.notSent.accountStopped',
} as const;

export type NotSent = keyof typeof WORDS;

const KNOWN = Object.keys(WORDS) as NotSent[];

/** The words for a detail named here; null for the engine's own. */
export function notSentKey(detail: string): (typeof WORDS)[NotSent] | null {
  const known = KNOWN.find((each) => each === detail);
  return known ? WORDS[known] : null;
}

/** What the daemon refuses a message with (`refusals.rs`), by its `reason`. */
const REASONS: Partial<Record<string, NotSent>> = {
  notReady: 'notReady',
  switching: 'switching',
  ended: 'ended',
  notRunning: 'ended',
};

/** Why a message did not go, where the person can do something about it; else empty. */
export function whyNotSent({ code, params }: ApiError): NotSent | '' {
  if (code === 'disconnected') return 'disconnected';
  if (code === 'instance_not_running') return 'accountStopped';
  return REASONS[params?.reason ?? ''] ?? '';
}
