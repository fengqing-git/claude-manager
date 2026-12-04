import { type QueryClient, useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { queryKeys } from '@/ipc/queryKeys';
import type { AuthStatus } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { useGuestBrowserState } from './guestBrowser';

/** Long enough to take in that websites want signing in again. */
const TURNED_ON_MS = 12_000;

/** How long a switch-off waits for word of a sign-out, which may come just after it. */
const SIGN_OUT_GRACE_MS = 600;

function isSignedIn(cache: QueryClient): boolean {
  const status = cache.getQueryData<AuthStatus>(queryKeys.auth);
  return status === undefined || (status.state === 'signedIn' && status.user !== undefined);
}

/**
 * A word when the accounts' browser changes while the app is open: the company turned the team
 * browser on or off, or someone else signed in. The first snapshot is no news, and neither is a
 * reconnect that says the same, nor the switch-off that signing out brings.
 */
export function useGuestBrowserToasts(): void {
  const { t } = useTranslation();
  const cache = useQueryClient();
  const isGuest = useGuestBrowserState();
  const known = useRef(isGuest);
  const pending = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(
    () => () => {
      if (pending.current !== null) clearTimeout(pending.current);
    },
    [],
  );

  useEffect(() => {
    if (isGuest === undefined) return;
    const before = known.current;
    known.current = isGuest;
    if (before === undefined || before === isGuest) return;
    if (pending.current !== null) {
      clearTimeout(pending.current);
      pending.current = null;
    }
    if (isGuest) {
      showToast(
        { title: t('browser.guest.turnedOn'), description: t('browser.guest.turnedOnHint') },
        { timeout: TURNED_ON_MS },
      );
      return;
    }
    pending.current = setTimeout(() => {
      pending.current = null;
      if (!isSignedIn(cache)) return;
      showToast({
        title: t('browser.guest.turnedOff'),
        description: t('browser.guest.turnedOffHint'),
      });
    }, SIGN_OUT_GRACE_MS);
  }, [isGuest, cache, t]);
}
