const MANUAL_REDIRECT = 'https://platform.claude.com/oauth/code/callback';

/**
 * Whether the sign-in page shows a code to paste into Claude Code instead of returning to it by
 * itself. Claude Code asks for such a page only where it cannot listen for the answer; a daemon
 * from before the page waited for Google Chrome made one of every page meanwhile.
 */
export function isManualSignIn(url: string): boolean {
  try {
    return new URL(url).searchParams.get('redirect_uri') === MANUAL_REDIRECT;
  } catch {
    return false;
  }
}
