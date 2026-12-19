import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { isManualSignIn } from '@/features/accounts/browser/guestBrowser';
import { isOver } from '@/features/engines/authorizations';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useDaemonEvents, useHost } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { EngineAuthorization, LoginRequest } from '@/ipc/types';
import { showToast, toastQueue } from '@/ui/Toast';

/**
 * The daemon opens sign-in pages in the account's own Chrome, where they sign in by itself:
 * nothing to paste. The interface says so and offers to open the page again.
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
  const announce = useCallback(
    (request: LoginRequest) => {
      // An engine's sign-in says all this itself, with the code's own field.
      const signIns = cache.getQueryData<EngineAuthorization[]>(queryKeys.authorizations) ?? [];
      if (signIns.some((each) => each.instance === request.instance && !isOver(each.state))) return;
      const view = instances?.find((candidate) => candidate.instance.id === request.instance);
      // Handed to the account's Chrome, the request ends at once; the word of it stays, with
      // the way to open the page again. A link with a code to paste (Chrome in Linux was not
      // there) works in any browser.
      const isManual = isManualSignIn(request.url);
      const delivered = !isManual;
      const description = t(
        isManual ? 'browser.guest.login.manualHint' : 'browser.guest.login.hint',
      );
      const title = view
        ? t('browser.guest.login.title', { name: view.instance.name })
        : t('browser.guest.login.titleNoName');
      const signature = JSON.stringify([title, description]);
      const previous = shown.current.get(request.requestId);
      if (previous?.signature === signature) return;
      if (previous) toastQueue.close(previous.key);
      const key = showToast({
        title,
        description,
        action: isManual
          ? {
              label: t('browser.guest.login.copy'),
              onAction: () => {
                void host
                  .copyText(request.url)
                  .then(() => showToast({ title: t('browser.guest.login.copied') }))
                  .catch((error: unknown) => showError(error, { instanceId: request.instance }));
              },
            }
          : view
            ? {
                label: t('browser.guest.login.reopen'),
                onAction: () => {
                  openAccountBrowser(client, request.instance, request.url).catch(
                    (error: unknown) => showError(error, { instanceId: request.instance }),
                  );
                },
              }
            : undefined,
      });
      shown.current.set(request.requestId, { signature, key, delivered });
    },
    [instances, cache, client, host, showError, t],
  );

  useEffect(() => {
    const active = new Set(requests.map((request) => request.requestId));
    for (const [id, toast] of shown.current) {
      if (!active.has(id)) {
        if (!toast.delivered) toastQueue.close(toast.key);
        shown.current.delete(id);
      }
    }
    for (const request of requests) announce(request);
  }, [requests, announce]);

  useDaemonEvents((event) => {
    if (event.event === 'login.requested') announce(event.data);
  });

  useEffect(
    () => () => {
      for (const toast of shown.current.values()) toastQueue.close(toast.key);
      shown.current.clear();
    },
    [],
  );
}
