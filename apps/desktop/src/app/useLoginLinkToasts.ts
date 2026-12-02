import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { browserHint, browserIsUnavailable } from '@/features/accounts/browser/browserText';
import { isOver } from '@/features/engines/authorizations';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { BrowserStatus, EngineAuthorization, LoginRequest } from '@/ipc/types';
import { showToast, toastQueue } from '@/ui/Toast';

/** The daemon opens sign-in pages; the interface explains failures and offers explicit retry. */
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
      const blocked = browserIsUnavailable(status);
      const delivered = status?.state === 'running';
      const title = view
        ? t(blocked ? 'browser.login.blocked' : 'browser.login.title', { name: view.instance.name })
        : t(blocked ? 'browser.login.blockedNoName' : 'browser.login.titleNoName');
      const description = blocked
        ? `${browserHint(status, t)} ${t('browser.login.hint')}`
        : t('browser.login.hint');
      const signature = JSON.stringify([title, description, status?.state]);
      const previous = shown.current.get(request.requestId);
      if (previous?.signature === signature) return;
      if (previous) toastQueue.close(previous.key);
      const key = showToast({
        title,
        description,
        tone: blocked ? 'warn' : 'neutral',
        action:
          view && !delivered
            ? {
                label: t('browser.retry'),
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
    [instances, cache, client, showError, t],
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
