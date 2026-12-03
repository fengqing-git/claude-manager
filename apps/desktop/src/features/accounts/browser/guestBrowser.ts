import { isMac } from '@/lib/platform';

/**
 * Whether accounts' browser is Google Chrome inside their own Linux, shown as an app of its own,
 * instead of the account browser on this computer. So it is on a Mac, for every account.
 */
export function usesGuestBrowser(): boolean {
  return isMac();
}

const MANUAL_REDIRECT = 'https://platform.claude.com/oauth/code/callback';

/**
 * Whether the sign-in page shows a code to paste into Claude Code. With the browser inside Linux
 * the daemon hands such a link on only while Google Chrome is not there.
 */
export function isManualSignIn(url: string): boolean {
  try {
    return new URL(url).searchParams.get('redirect_uri') === MANUAL_REDIRECT;
  } catch {
    return false;
  }
}
