import { useCallback, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useInstanceBySlot } from '@/ipc/queries';
import { showToast } from '@/ui/Toast';
import { useChatStore } from './chatStore';
import { type FileTarget, guestPath, sessionFolder } from './fileLinks';

/**
 * What a tab's messages do with a link: a web page opens in the account's own browser, a file
 * in this computer's editor when it sits in a folder shared with the account.
 */
export function useMessageLinks(tabId: string) {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  // Read when used: it changes with every refresh of the accounts, and the links of every row drawn
  // must stay the same functions.
  const errorToast = useErrorToast();
  const showError = useRef(errorToast);
  showError.current = errorToast;
  const tab = useTerminalStore((state) => state.tabs[tabId]);
  const view = useInstanceBySlot(tab?.slot ?? -1);
  const instance = view?.instance.id;
  const name = view?.instance.name ?? '';
  const worktree = useChatStore((state) => state.chats[tabId]?.worktree?.path ?? null);
  const cwd = tab && sessionFolder(tab.cwd, worktree);
  // A conversation that is no tab (協作) opens as the account around it says.
  const openElsewhere = useOpenWebLink();

  const openLink = useCallback(
    (url: string) => {
      if (!instance) {
        openElsewhere(url);
        return;
      }
      openAccountBrowser(client, instance, url).catch((error: unknown) =>
        showError.current(error, { instanceId: instance }),
      );
    },
    [client, openElsewhere, instance],
  );

  const openPath = useCallback(
    (target: FileTarget) => {
      if (!instance || cwd === undefined) return;
      const notShared = () =>
        showToast({
          title: t('chat.links.notSharedTitle'),
          description: t('chat.links.notShared', { name }),
          tone: 'error',
        });
      const path = guestPath(target.path, cwd);
      if (path === null) {
        notShared();
        return;
      }
      host.openInEditor(instance, path, target.line).catch((error: unknown) => {
        const apiError = toApiError(error);
        if (apiError.code === 'folder_not_shared') {
          notShared();
        } else if (apiError.code === 'not_found') {
          showToast({
            title: t('chat.links.notFoundTitle'),
            description: t('chat.links.notFound', { path: target.path }),
            tone: 'error',
          });
        } else {
          showError.current(apiError, { instanceId: instance });
        }
      });
    },
    [host, instance, cwd, name, t],
  );

  return { openLink, openPath };
}
