import { useQuery, useQueryClient } from '@tanstack/react-query';
import { createContext, useCallback, useContext, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { toLanguage } from '@/i18n';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { isOpenElsewhere } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId, InstanceView } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { describeAccountError } from '../hiddenProxy';
import { readGuestBrowser } from './guestBrowser';

/** What `browser.open` takes; `mailto:` and the like stay this computer's. */
const WEB_LINK = /^https?:\/\//i;

/** The account whose conversation the links below belong to; none outside one. */
const LinkAccount = createContext<InstanceId | null>(null);

export const LinkAccountProvider = LinkAccount.Provider;

/** The account in the slot; the caller is drawn again only when that changes. */
export function useAccountInSlot(slot: number | undefined): InstanceId | null {
  const client = useDaemon();
  const { data } = useQuery({
    queryKey: queryKeys.instances,
    queryFn: () => client.call('instance.list', null),
    select: (list: InstanceView[]) =>
      list.find((view) => view.instance.slot === slot)?.instance.id ?? null,
  });
  return data ?? null;
}

/**
 * Opens a link clicked in an account's terminal or conversation: with the team browser a web page
 * opens in the account's own Google Chrome, anything else on this computer. `account` is the one
 * the link belongs to, by default the surrounding `LinkAccountProvider`'s. The function never
 * changes, so rows and terminals holding it are not drawn or connected again.
 */
export function useOpenWebLink(): (url: string, account?: InstanceId | null) => void {
  const client = useDaemon();
  const host = useHost();
  const cache = useQueryClient();
  const surrounding = useRef<InstanceId | null>(null);
  surrounding.current = useContext(LinkAccount);
  // Not `useErrorToast`: it follows accounts, proxies and folders, and every row with a link
  // would be drawn again with each of their changes.
  const { i18n } = useTranslation();

  return useCallback(
    (url: string, account: InstanceId | null = surrounding.current) => {
      // Read at the click: the team browser may have been turned on or off since the last draw.
      if (!account || !readGuestBrowser(cache) || !WEB_LINK.test(url)) {
        void host.openExternal(url);
        return;
      }
      openAccountBrowser(client, cache, account, url).catch((error: unknown) => {
        // The shell's status about it asks whether to take Chrome over instead.
        if (isOpenElsewhere(error)) return;
        const view = cache
          .getQueryData<InstanceView[]>(queryKeys.instances)
          ?.find((each) => each.instance.id === account);
        const text = describeAccountError(toApiError(error), view, toLanguage(i18n.language));
        showToast({ title: text.title, description: text.hint, tone: 'error' });
      });
    },
    [client, host, cache, i18n],
  );
}
