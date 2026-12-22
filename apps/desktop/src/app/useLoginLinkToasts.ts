import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { isManualSignIn } from '@/features/accounts/browser/guestBrowser';
import { isOver } from '@/features/engines/authorizations';
import { failureText } from '@/features/engines/engineText';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { EngineAuthorization, LoginFinished, LoginRequest } from '@/ipc/types';
import { showToast, type ToastMessage, toastQueue } from '@/ui/Toast';
import { INSTALL_NOTICE_MS } from './useChromeFailures';

/** Long enough for somebody who looked elsewhere while Chrome was being installed. */
const ENDED_NOTICE_MS = 15_000;

interface Shown {
  signature: string;
  key: string;
  /** Its page is in Chrome: the word of it stays once the request is over. */
  isDelivered: boolean;
  /** The person was told that its page waits for Chrome. */
  isHeld: boolean;
}

/**
 * The daemon opens sign-in pages in the account's own Chrome, where they sign in by itself:
 * nothing to paste. The interface says so and offers to open the page again. While the account
 * has no Chrome it says what the page waits for, or why Chrome is not there; the page is never
 * offered to another browser.
 */
export function useLoginLinkToasts(): void {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const { data: requests = [] } = useQuery<LoginRequest[]>({
    queryKey: queryKeys.logins,
    queryFn: () => [],
    initialData: [],
  });
  const shown = useRef(new Map<string, Shown>());
  const announce = useCallback(
    (request: LoginRequest) => {
      // An engine's sign-in says all this itself, with the code's own field.
      const signIns = cache.getQueryData<EngineAuthorization[]>(queryKeys.authorizations) ?? [];
      if (signIns.some((each) => each.instance === request.instance && !isOver(each.state))) return;
      const view = instances?.find((candidate) => candidate.instance.id === request.instance);
      const { browser } = request;
      if (browser && !view) return;
      const name = view?.instance.name ?? '';
      const open = () => {
        openAccountBrowser(client, request.instance, request.url).catch((error: unknown) =>
          showError(error, { instanceId: request.instance }),
        );
      };
      // Handed to the account's Chrome, the request ends at once; the word of it stays, with
      // the way to open the page again. One whose page shows a code waits until that is pasted.
      const isManual = isManualSignIn(request.url);
      const message: ToastMessage =
        browser?.kind === 'preparing'
          ? {
              title: t('browser.guest.login.preparing', { name }),
              description: t('browser.guest.login.preparingHint'),
            }
          : browser?.kind === 'failed'
            ? {
                title: t('browser.guest.login.failed', { name }),
                description: failureText(t, 'cli', browser.error, view),
                tone: 'error',
                action: { label: t('browser.guest.login.retry'), onAction: open },
              }
            : {
                title: view
                  ? t('browser.guest.login.title', { name })
                  : t('browser.guest.login.titleNoName'),
                description: t(
                  isManual ? 'browser.guest.login.manualHint' : 'browser.guest.login.hint',
                ),
                action: view && { label: t('browser.guest.login.reopen'), onAction: open },
              };
      const signature = JSON.stringify([message.title, message.description]);
      const previous = shown.current.get(request.requestId);
      if (previous?.signature === signature) return;
      if (previous) toastQueue.close(previous.key);
      const isHeld = browser !== undefined;
      const key = showToast(message, isHeld ? { timeout: INSTALL_NOTICE_MS } : {});
      shown.current.set(request.requestId, {
        signature,
        key,
        isDelivered: !isHeld && !isManual,
        isHeld,
      });
    },
    [instances, cache, client, showError, t],
  );

  /** Whoever was told that the page opens by itself hears that it no longer does. */
  const finish = useCallback(
    ({ requestId, instance, outcome }: LoginFinished) => {
      const told = shown.current.get(requestId);
      if (!told?.isHeld || outcome !== 'expired') return;
      toastQueue.close(told.key);
      shown.current.delete(requestId);
      const view = instances?.find((candidate) => candidate.instance.id === instance);
      showToast(
        {
          title: t('browser.guest.login.ended', { name: view?.instance.name ?? '' }),
          description: t('browser.guest.login.endedHint'),
          tone: 'warn',
        },
        { timeout: ENDED_NOTICE_MS },
      );
    },
    [instances, t],
  );

  useEffect(() => {
    const active = new Set(requests.map((request) => request.requestId));
    for (const [id, toast] of shown.current) {
      if (!active.has(id)) {
        if (!toast.isDelivered) toastQueue.close(toast.key);
        shown.current.delete(id);
      }
    }
    for (const request of requests) announce(request);
  }, [requests, announce]);

  useDaemonEvents((event) => {
    if (event.event === 'login.requested') announce(event.data);
    if (event.event === 'login.finished') finish(event.data);
  });

  useEffect(
    () => () => {
      for (const toast of shown.current.values()) toastQueue.close(toast.key);
      shown.current.clear();
    },
    [],
  );
}
