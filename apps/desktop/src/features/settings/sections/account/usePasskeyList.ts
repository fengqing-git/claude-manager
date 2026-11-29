import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { useDaemonMutation } from '@/ipc/mutations';
import { usePasskeys } from '@/ipc/queries';
import { showToast } from '@/ui/Toast';

/** While a passkey is being added in the browser, the list is read this often… */
export const WATCH_EVERY = 3_000;
/** …for this long, unless it arrives first. */
export const WATCH_FOR = 4 * 60_000;

interface Watch {
  /** The passkeys there were before the page opened. */
  known: ReadonlySet<string>;
  until: number;
}

/**
 * The person's passkeys, and adding one. The server's one-time page in the system browser adds
 * it and nobody tells the app, so the list is read again whenever the window comes back to the
 * front, and gently every few seconds for a few minutes after the page opened, until it shows.
 */
export function usePasskeyList() {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const [watch, setWatch] = useState<Watch | null>(null);
  const query = usePasskeys(watch ? WATCH_EVERY : false);
  const { data: passkeys, refetch } = query;

  // React Query's own focus check only sees `visibilitychange`, which switching windows in
  // Tauri doesn't fire.
  useEffect(() => {
    const look = () => {
      if (document.visibilityState !== 'hidden') void refetch({ cancelRefetch: false });
    };
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
    };
  }, [refetch]);

  useEffect(() => {
    if (!watch) return;
    const timer = window.setTimeout(() => setWatch(null), Math.max(0, watch.until - Date.now()));
    return () => window.clearTimeout(timer);
  }, [watch]);

  useEffect(() => {
    if (!watch || !passkeys?.some((passkey) => !watch.known.has(passkey.id))) return;
    setWatch(null);
    showToast({ tone: 'success', title: t('accountSection.passkeys.added') });
  }, [passkeys, watch, t]);

  const open = useDaemonMutation('auth.addPasskey', {
    onSuccess({ url }) {
      setWatch({
        known: new Set((passkeys ?? []).map((passkey) => passkey.id)),
        until: Date.now() + WATCH_FOR,
      });
      host.openExternal(url).catch((error: unknown) => showError(error));
    },
    onError: (error) => showError(error),
  });

  return {
    query,
    /** Opens the server's page that adds a passkey, in the system browser. */
    add: () => open.mutate(null),
    isOpening: open.isPending,
    /** A page that adds a passkey is open, and the list waits for what it adds. */
    isWatching: watch !== null,
  };
}
