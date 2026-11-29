import { useQueryClient } from '@tanstack/react-query';
import { useRef } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useAuthMutation, useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { AuthStatus, WebSignIn, WebSignInMethod } from '@/ipc/types';

/** The page the daemon gave for the sign-in that waits, to open again on request. */
interface OpenedPage {
  method: WebSignInMethod;
  url: string;
}

/**
 * Signing in with GitHub, Google or a passkey in the system browser. The daemon waits for the
 * browser to come back and says how it went in `AuthStatus.webSignIn`; this starts it, opens
 * the page, opens it again, and stops waiting.
 */
export function useWebSignIn(current: WebSignIn | undefined) {
  const host = useHost();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const page = useRef<OpenedPage | null>(null);

  const open = (url: string) => {
    host.openExternal(url).catch((error: unknown) => showError(error));
  };

  const start = useDaemonMutation('auth.startWebSignIn', {
    onSuccess({ url }, { method }) {
      page.current = { method, url };
      // Waiting at once, whichever comes first: this answer or the daemon's `auth.changed`.
      queryClient.setQueryData<AuthStatus>(queryKeys.auth, (status) => {
        if (status?.state !== 'signedOut') return status;
        const before = status.webSignIn;
        if (before?.state === 'waiting' && before.method === method) return status;
        return { ...status, webSignIn: { method, state: 'waiting' } };
      });
      open(url);
    },
  });
  const cancel = useAuthMutation('auth.cancelWebSignIn', {
    onSuccess() {
      page.current = null;
    },
  });

  const begin = (method: WebSignInMethod) => {
    if (start.isPending) return;
    start.mutate({ method });
  };

  return {
    /** The method whose page is being asked for, if any. */
    starting: start.isPending ? (start.variables?.method ?? null) : null,
    /** Why the last start failed; it never reached the browser. */
    error: start.error ? toApiError(start.error) : null,
    isCancelling: cancel.isPending,
    start: begin,
    /** Opens the page again; started afresh when it's gone, such as after the app restarted. */
    reopen() {
      if (!current) return;
      const known = page.current;
      if (known?.method === current.method) open(known.url);
      else begin(current.method);
    },
    /** Stops waiting, or puts a failed one away, back to every way of signing in. */
    cancel() {
      if (cancel.isPending) return;
      start.reset();
      cancel.mutate(null);
    },
  };
}

export type WebSignInControls = ReturnType<typeof useWebSignIn>;
