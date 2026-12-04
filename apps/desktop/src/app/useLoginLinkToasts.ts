import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { browserHint, browserIsUnavailable } from '@/features/accounts/browser/browserText';
import { isManualSignIn, readGuestBrowser } from '@/features/accounts/browser/guestBrowser';
import { isOver } from '@/features/engines/authorizations';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useDaemonEvents, useHost } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { BrowserStatus, EngineAuthorization, LoginRequest } from '@/ipc/types';
import { showToast, toastQueue } from '@/ui/Toast';

/**
 * The daemon opens sign-in pages; the interface explains failures and offers explicit retry. With
 * the team browser the page opens in the account's own Chrome and signs in by itself: nothing to
 * paste, and no account browser on this computer to speak of.
 */
export function useLoginLinkToasts(): void {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const cache = useQueryClient();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const { data: requests = [] } = useQuery<LoginRequest[]>({
    queryKey: queryKeys.logins,
    queryFn: () => [],
    initialData: [],
  });
  const shown = useRef(new Map<string, { signature: string; key: string; delivered: boolean }>());
  const announceLatest = useRef<(request: LoginRequest, status: BrowserStatus | null) => void>(
    () => {},
  );
  const announce = useCallback(
    (request: LoginRequest, status: BrowserStatus | null) => {
      // An engine's sign-in says all this itself, with the code's own field.
      const signIns = cache.getQueryData<EngineAuthorization[]>(queryKeys.authorizations) ?? [];
      if (signIns.some((each) => each.instance === request.instance && !isOver(each.state))) return;
      const view = instances?.find((candidate) => candidate.instance.id === request.instance);
      const isGuest = readGuestBrowser(cache);
      // The daemon keeps no state for an account's Chrome.
      const known = isGuest ? null : status;
      const blocked = browserIsUnavailable(known);
      // Handing the page to the account's Chrome ends the request at once; the word of it
      // stays, with the way to open the page again.
      // Chrome in Linux was not there: this link has a code to paste and works anywhere.
      const isManualGuest = isGuest && isManualSignIn(request.url);
      const delivered = !isManualGuest && (isGuest || known?.state === 'running');
      const hint = t(
        isManualGuest
          ? 'browser.guest.login.manualHint'
          : isGuest
            ? 'browser.guest.login.hint'
            : 'browser.login.hint',
      );
      const noName = isGuest ? 'browser.guest.login.titleNoName' : 'browser.login.titleNoName';
      const named = isGuest ? 'browser.guest.login.title' : 'browser.login.title';
      const title = view
        ? t(blocked ? 'browser.login.blocked' : named, { name: view.instance.name })
        : t(blocked ? 'browser.login.blockedNoName' : noName);
      const description = blocked ? `${browserHint(known, t)} ${hint}` : hint;
      const signature = JSON.stringify([title, description, known?.state]);
      const previous = shown.current.get(request.requestId);
      if (previous?.signature === signature) return;
      if (previous) toastQueue.close(previous.key);
      const key = showToast({
        title,
        description,
        tone: blocked ? 'warn' : 'neutral',
        action: isManualGuest
          ? {
              label: t('browser.guest.login.copy'),
              onAction: () => {
                void host
                  .copyText(request.url)
                  .then(() => showToast({ title: t('browser.guest.login.copied') }))
                  .catch((error: unknown) => showError(error, { instanceId: request.instance }));
              },
            }
          : view && (isGuest || !delivered)
            ? {
                label: t(isGuest ? 'browser.guest.login.reopen' : 'browser.retry'),
                onAction: () => {
                  void openAccountBrowser(client, cache, request.instance, request.url)
                    .then((next) => announceLatest.current(request, next))
                    .catch((error: unknown) => showError(error, { instanceId: request.instance }));
                },
              }
            : undefined,
      });
      shown.current.set(request.requestId, { signature, key, delivered });
    },
    [instances, cache, client, host, showError, t],
  );
  announceLatest.current = announce;

  useEffect(() => {
    const active = new Set(requests.map((request) => request.requestId));
    for (const [id, toast] of shown.current) {
      if (!active.has(id)) {
        if (!toast.delivered) toastQueue.close(toast.key);
        shown.current.delete(id);
      }
    }
    for (const request of requests) {
      announce(
        request,
        cache.getQueryData<BrowserStatus | null>(queryKeys.browser(request.instance)) ?? null,
      );
    }
  }, [requests, cache, announce]);

  useDaemonEvents((event) => {
    if (event.event === 'login.requested') {
      announce(
        event.data,
        cache.getQueryData<BrowserStatus | null>(queryKeys.browser(event.data.instance)) ?? null,
      );
      return;
    }
    if (event.event === 'browser.guest') {
      // The requests still waiting now open in the other browser: their words change with it.
      for (const request of cache.getQueryData<LoginRequest[]>(queryKeys.logins) ?? []) {
        announce(
          request,
          cache.getQueryData<BrowserStatus | null>(queryKeys.browser(request.instance)) ?? null,
        );
      }
      return;
    }
    if (event.event !== 'browser.status') return;
    for (const request of cache.getQueryData<LoginRequest[]>(queryKeys.logins) ?? []) {
      if (request.instance === event.data.instance) announce(request, event.data);
    }
  });

  useEffect(
    () => () => {
      for (const toast of shown.current.values()) toastQueue.close(toast.key);
      shown.current.clear();
    },
    [],
  );
}
