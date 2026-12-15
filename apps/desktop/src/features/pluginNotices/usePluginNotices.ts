import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { pluginKeys, useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import type { PluginNoticeRequest } from '@/ipc/client';
import { useDaemonEvents, useHost } from '@/ipc/DaemonProvider';
import { useAuthStatus } from '@/ipc/queries';
import type { InstalledPlugins, PluginNotice } from '@/ipc/types';
import { isPageInactive, usePageActive } from '@/lib/pageVisibility';
import { noticeBoard } from './noticeBoard';
import {
  MAX_BODY_CHARS,
  MAX_NAME_CHARS,
  MAX_TITLE_CHARS,
  plainLine,
  plainParagraphs,
} from './plainText';
import { openNoticePage } from './pluginPages';

/**
 * Plugins' notifications are for whoever is signed in: those on screen or waiting go when they
 * sign out, which takes the app away (and this with it), or when someone else signs in.
 */
function useNoticesOfWhoIsSignedIn(): void {
  const { data: status } = useAuthStatus();
  const member = status?.state === 'signedIn' ? status.user?.id : undefined;
  const known = useRef(member);
  useEffect(() => {
    if (member && known.current && member !== known.current) noticeBoard.clear();
    if (member) known.current = member;
  }, [member]);
  useEffect(() => () => noticeBoard.clear(), []);
}

function requestOf(notice: PluginNotice): PluginNoticeRequest {
  return {
    plugin: notice.plugin,
    name: plainLine(notice.name, MAX_NAME_CHARS) || plainLine(notice.slug, MAX_NAME_CHARS),
    title: plainLine(notice.title, MAX_TITLE_CHARS),
    body: plainParagraphs(notice.body, MAX_BODY_CHARS),
    ...(notice.page ? { page: notice.page } : {}),
  };
}

/**
 * Plugins' notifications (`plugin.notified`): shown in the window while it is in front. Away
 * from it, macOS shows them as system notifications; where it can't, the window keeps them for
 * when it is in front again. A click on a system notification opens the plugin's page, the one
 * a click in the window would.
 */
export function usePluginNotices(): void {
  const host = useHost();
  const queryClient = useQueryClient();
  const isActive = usePageActive();
  // Kept loaded and current: a click on a system notification looks its plugin up in it.
  useInstalledPlugins();
  useNoticesOfWhoIsSignedIn();

  useDaemonEvents((event) => {
    if (event.event !== 'plugin.notified') return;
    const notice = event.data;
    if (!isPageInactive()) {
      noticeBoard.show(notice);
      return;
    }
    void host
      .showPluginNotice(requestOf(notice))
      .catch(() => false)
      .then((isShown) => {
        if (isShown) return;
        if (isPageInactive()) noticeBoard.hold(notice);
        else noticeBoard.show(notice);
      });
  });

  useEffect(() => {
    if (isActive) noticeBoard.release();
  }, [isActive]);

  useEffect(
    () =>
      host.onPluginNoticeOpened(({ plugin, page }) => {
        const list = queryClient.getQueryData<InstalledPlugins>(pluginKeys.list);
        openNoticePage(
          list?.plugins.find((entry) => entry.id === plugin),
          page,
        );
      }),
    [host, queryClient],
  );
}
