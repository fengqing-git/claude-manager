import { type QueryClient, useQuery } from '@tanstack/react-query';
import { queryKeys } from '@/ipc/queryKeys';

/**
 * Whether the accounts' browser is Google Chrome inside their own Linux, shown as an app of its
 * own, instead of the account browser on this computer: the team browser, which the company
 * turns on for whoever is signed in. `undefined` until the first snapshot says.
 */
export function useGuestBrowserState(): boolean | undefined {
  const { data } = useQuery({
    queryKey: queryKeys.guestBrowser,
    queryFn: (): boolean => false,
    // Only the snapshot and `browser.guest` say; there is nothing to ask for.
    enabled: false,
  });
  return data;
}

/** Whether the accounts' browser is Google Chrome inside their Linux; follows each change. */
export function useGuestBrowser(): boolean {
  return useGuestBrowserState() ?? false;
}

/** The same, read when it is needed outside drawing, such as when a link is clicked. */
export function readGuestBrowser(cache: QueryClient): boolean {
  return cache.getQueryData<boolean>(queryKeys.guestBrowser) ?? false;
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
