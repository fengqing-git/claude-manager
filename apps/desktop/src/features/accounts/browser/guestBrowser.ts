const MANUAL_REDIRECT = 'https://platform.claude.com/oauth/code/callback';

/**
 * Whether the sign-in page shows a code to paste into Claude Code. The daemon hands such a link
 * on only while the account's Google Chrome is not there.
 */
export function isManualSignIn(url: string): boolean {
  try {
    return new URL(url).searchParams.get('redirect_uri') === MANUAL_REDIRECT;
  } catch {
    return false;
  }
}
