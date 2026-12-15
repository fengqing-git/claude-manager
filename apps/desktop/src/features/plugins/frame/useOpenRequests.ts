import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { providePluginPageOpener } from '@/features/pluginNotices/pluginPages';
import { pluginKeys } from '@/features/plugins/installed/usePlugins';
import { useDaemonEvents } from '@/ipc/DaemonProvider';
import type { InstalledPlugins } from '@/ipc/types';
import { availabilityOf } from './availability';
import { useShowPluginPage } from './openPlugin';

/** A plugin may ask to show a page at most this often. */
const OPEN_INTERVAL = 2000;

/**
 * Shows the page a plugin asks for (`plugin.uiOpen`), as if the person opened it: its window, its
 * sidebar page, or the plugins' settings. Only a running plugin that is on and not blocked is
 * heard, and not more than once every two seconds; panel tabs and toolbar popovers stay as
 * they are, opened by the person alone. Plugins' notifications get the same way of showing pages,
 * for the page a click on one opens.
 */
export function usePluginOpenRequests(): void {
  const queryClient = useQueryClient();
  const show = useShowPluginPage();
  const lastOpened = useRef(new Map<string, number>());
  useEffect(() => providePluginPageOpener(show), [show]);
  useDaemonEvents((event) => {
    if (event.event !== 'plugin.uiOpen') return;
    const list = queryClient.getQueryData<InstalledPlugins>(pluginKeys.list);
    const plugin = list?.plugins.find((entry) => entry.id === event.data.plugin);
    const placement = plugin?.placements.find((entry) => entry.id === event.data.page);
    if (!plugin || !placement || availabilityOf(plugin) !== 'ready') return;
    const now = Date.now();
    if (now - (lastOpened.current.get(plugin.id) ?? Number.NEGATIVE_INFINITY) < OPEN_INTERVAL)
      return;
    lastOpened.current.set(plugin.id, now);
    if (placement.place !== 'crewPanel' && placement.place !== 'toolbar') show(plugin, placement);
  });
}
