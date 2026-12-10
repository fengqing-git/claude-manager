import type { ApiError } from '@/ipc/types';

/**
 * Why the system's verification let nothing through. Nothing changed: no QR code was made, or
 * the switch stays off, and the same button tries again.
 */
export type PresenceProblem =
  | { kind: 'cancelled' }
  | { kind: 'failed' }
  | { kind: 'timedOut' }
  /** Too many misses in a row; the daemon shows no dialog for `seconds`. */
  | { kind: 'paused'; seconds: number }
  /** Another system dialog of this app is showing. */
  | { kind: 'busy' };

/**
 * What asked the system to verify the person, which decides how the note says to try again:
 * making the add sheet's QR code, 「允許」 under a request, the full-access or the terminal
 * dialog, the phone remote switch, or one of a phone's own switches.
 */
export type PresencePurpose = 'addPhone' | 'pair' | 'fullAccess' | 'terminal' | 'enable' | 'switch';

/** What the status line under a switch, the request or in the full-access dialog says. */
export type PresenceState =
  | { kind: 'waiting' }
  | PresenceProblem
  /** The computer has nothing to verify with, so the app's own confirmation alone allowed it. */
  | { kind: 'unverified' };

/** Why the app's confirmation alone allowed it, for the computer at hand. */
export function unverifiedHint(windows: boolean) {
  return windows
    ? 'settings.phone.presence.windows.unverifiedHint'
    : 'settings.phone.presence.unverifiedHint';
}

/** The daemon's refusal as a presence problem; `null` for any other error. */
export function presenceProblem(error: ApiError): PresenceProblem | null {
  switch (error.code) {
    case 'presence_cancelled':
      return { kind: 'cancelled' };
    case 'presence_failed':
      return { kind: 'failed' };
    case 'presence_timed_out':
      return { kind: 'timedOut' };
    case 'rate_limited': {
      if (error.params?.reason !== 'presence') return null;
      const seconds = Number(error.params.retryAfter);
      return { kind: 'paused', seconds: Number.isFinite(seconds) && seconds > 0 ? seconds : 30 };
    }
    case 'busy':
      return error.params?.reason === 'presence' ? { kind: 'busy' } : null;
    default:
      return null;
  }
}
