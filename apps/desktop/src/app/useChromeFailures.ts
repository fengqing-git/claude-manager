import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { useProxyFix } from '@/features/errors/useProxyFix';
import { toLanguage } from '@/i18n';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor, isOpenElsewhere } from '@/ipc/desktopApp';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId, InstanceView } from '@/ipc/types';
import { showToast, toastQueue } from '@/ui/Toast';

/** An installation's notice stays until it ends, or the person closes it. */
export const INSTALL_NOTICE_MS = 2 * 60 * 60 * 1000;

/**
 * An account's Google Chrome has no line under the account: it is its own app in the Dock.
 * While the shell installs it, or when it cannot open it, there is no window of it to say so,
 * so this one does.
 */
export function useChromeFailures(): void {
  const { t, i18n } = useTranslation();
  const host = useHost();
  const cache = useQueryClient();
  const fixOf = useProxyFix();
  const latest = useRef({ t, language: i18n.language, fixOf });
  latest.current = { t, language: i18n.language, fixOf };
  const installing = useRef(new Map<InstanceId, string>());

  useEffect(
    () =>
      desktopAppFor(host).onStatus((status) => {
        if (status.app !== 'chrome') return;
        const shown = installing.current.get(status.instance);
        if (status.phase !== 'installing' && shown !== undefined) {
          toastQueue.close(shown);
          installing.current.delete(status.instance);
        }
        const isNewInstall = status.phase === 'installing' && shown === undefined;
        // Shown by another Claude Manager: useOpenElsewhere asks about taking it over.
        if (!isNewInstall && (!status.error || isOpenElsewhere(status.error))) return;
        const view = cache
          .getQueryData<InstanceView[]>(queryKeys.instances)
          ?.find((each) => each.instance.id === status.instance);
        if (!view) return;
        const { t: say, language, fixOf } = latest.current;
        if (isNewInstall) {
          const key = showToast(
            {
              title: say('browser.guest.installing', { name: view.instance.name }),
              description: say('browser.guest.installingHint'),
            },
            { timeout: INSTALL_NOTICE_MS },
          );
          installing.current.set(status.instance, key);
          return;
        }
        if (!status.error) return;
        showToast({
          title: say('browser.guest.failed', { name: view.instance.name }),
          description: describeAccountError(status.error, view, toLanguage(language)).title,
          tone: 'error',
          action: fixOf(status.error, status.instance),
        });
      }),
    [host, cache],
  );
}
