import type { MockRuntime } from './runtime';

/**
 * What the system's verification answers in the mock: `verified` (Touch ID, the login password,
 * Windows Hello), `cancelled`, `failed`, `timedOut` (nobody answered), or `unavailable` (the
 * computer has nothing to verify with, so the app's own confirmation stands alone).
 * `?presence=<answer>` picks one for the browser preview; `scenarios.presenceAnswers` at any time.
 */
export const MOCK_PRESENCE_ANSWERS = [
  'verified',
  'cancelled',
  'failed',
  'timedOut',
  'unavailable',
] as const;

export type MockPresenceAnswer = (typeof MOCK_PRESENCE_ANSWERS)[number];

export function presenceFromUrl(): MockPresenceAnswer {
  if (typeof window === 'undefined') return 'verified';
  const value = new URLSearchParams(window.location.search).get('presence');
  return MOCK_PRESENCE_ANSWERS.find((answer) => answer === value) ?? 'verified';
}

/** How long the person takes with the system's dialog in the preview. */
const DIALOG_DELAY = 1_600;
/** `PRESENCE_TIMEOUT` in cm-proto, in seconds. */
const TIMEOUT_SECONDS = 60;
/** The daemon's gate: misses in a row before it pauses, the first pause and the longest. */
const FREE_MISSES = 3;
const FIRST_PAUSE = 30_000;
const LONGEST_PAUSE = 5 * 60_000;

/**
 * The daemon's gate in front of the system's dialog: one dialog at a time, and a pause after
 * misses in a row. Throws the daemon's errors; resolves whether the app's confirmation alone
 * allowed it.
 */
export class MockPresence {
  answer: MockPresenceAnswer;
  private isAsking = false;
  private misses = 0;
  private pausedUntil = 0;

  constructor(private readonly runtime: MockRuntime) {
    this.answer = presenceFromUrl();
  }

  async confirm(): Promise<{ isUnverified: boolean }> {
    const { runtime } = this;
    if (this.isAsking) {
      runtime.fail('busy', 'the system is verifying the person already', { reason: 'presence' });
    }
    const wait = this.pausedUntil - runtime.now();
    if (wait > 0) {
      runtime.fail('rate_limited', 'too many system verifications missed in a row', {
        retryAfter: String(Math.ceil(wait / 1000)),
        reason: 'presence',
      });
    }
    this.isAsking = true;
    try {
      if (runtime.options.live) await runtime.sleep(DIALOG_DELAY);
    } finally {
      this.isAsking = false;
    }
    const answer = this.answer;
    if (answer === 'verified' || answer === 'unavailable') {
      if (answer === 'verified') this.misses = 0;
      return { isUnverified: answer === 'unavailable' };
    }
    this.missed();
    switch (answer) {
      case 'cancelled':
        return runtime.fail('presence_cancelled', "the person closed the system's verification");
      case 'failed':
        return runtime.fail('presence_failed', 'the system did not verify the person', {
          reason: 'failed',
        });
      case 'timedOut':
        return runtime.fail('presence_timed_out', 'nobody answered in time', {
          seconds: String(TIMEOUT_SECONDS),
        });
    }
  }

  private missed(): void {
    this.misses += 1;
    const beyond = this.misses - FREE_MISSES;
    if (beyond >= 0) {
      const pause = Math.min(FIRST_PAUSE * 2 ** Math.min(beyond, 8), LONGEST_PAUSE);
      this.pausedUntil = this.runtime.now() + pause;
    }
  }
}
