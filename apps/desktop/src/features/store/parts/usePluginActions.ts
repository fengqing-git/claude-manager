import {
  MutationObserver as QueryMutationObserver,
  useMutation,
  useQueryClient,
} from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { pluginKeys, useUpdateGate } from '@/features/plugins/installed';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { showToast } from '@/ui/Toast';
import { progressShare, useProgressStore, useWorkUnderWay } from '../data/installProgress';
import { pluginStateOf } from '../data/pluginState';
import { useInstalledPlugins } from '../data/useInstalledPlugins';
import type { InstalledPlugin, OfferState, PluginSupport } from '../types';
import { focusAfterPanel } from './focusAfterPanel';

export interface ActionTarget {
  id: string;
  slug: string;
  name: string;
  icon: string | null;
  maintenance: boolean;
  support: PluginSupport;
}

/**
 * What the store's buttons do, shared by the list and a plugin's page: 「取得」 opens the
 * install panel, 「更新」 updates in place, asking first when that ends a session the plugin
 * hosts (`updateDialog`, for `EndsSessionDialog`), and the ring stops an install under way.
 */
export function usePluginActions() {
  const { t } = useTranslation();
  const client = useDaemon();
  const cache = useQueryClient();
  const installed = useInstalledPlugins();
  const progress = useProgressStore((state) => state.bySlug);
  const underWay = useWorkUnderWay();
  const gate = useUpdateGate();
  const [panel, setPanel] = useState<Pick<ActionTarget, 'slug' | 'name' | 'icon'> | null>(null);
  const afterPanel = useRef<(() => void) | null>(null);
  const cancel = useMutation({
    mutationFn: (slug: string) => client.call('plugin.cancel', { slug }),
  });
  // Under the 已安裝 page's own key, so each place shows an update the other started.
  const updateOf = (plugin: InstalledPlugin, name: string) =>
    new QueryMutationObserver(cache, {
      mutationKey: pluginKeys.update(plugin.id),
      mutationFn: () => client.call('plugin.update', { plugin: plugin.id }),
      onSettled: () => {
        useProgressStore.getState().clear(plugin.slug);
        return cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true });
      },
      onError: (error) => {
        const apiError = toApiError(error);
        if (apiError.code === 'cancelled') return;
        showToast({
          tone: 'error',
          title: t('store.update.failed', { name }),
          description: describeError(apiError, currentLanguage()).title,
        });
      },
    });
  return {
    installed,
    stateOf: (target: ActionTarget): OfferState =>
      pluginStateOf(target, installed.find(target.slug, target.id)),
    blockOf: (target: ActionTarget) => installed.find(target.slug, target.id)?.blocked ?? null,
    progressOf: (target: ActionTarget): number | undefined => {
      const plugin = installed.find(target.slug, target.id);
      const isUnderWay =
        underWay.installing.has(target.slug) ||
        // One the daemon started by itself has no mutation here.
        (plugin !== undefined && (underWay.updating.has(plugin.id) || plugin.updating === true));
      return isUnderWay ? (progressShare(progress[target.slug]) ?? 0) : undefined;
    },
    get: (target: ActionTarget) => {
      afterPanel.current = focusAfterPanel();
      setPanel({ slug: target.slug, name: target.name, icon: target.icon });
    },
    update: (target: ActionTarget) => {
      const plugin = installed.find(target.slug, target.id);
      if (!plugin) return;
      gate.update(plugin, () => {
        updateOf(plugin, target.name)
          .mutate()
          .catch(() => undefined);
      });
    },
    updateDialog: gate.dialog,
    stop: (target: ActionTarget) => cancel.mutate(target.slug),
    panel,
    closePanel: () => {
      setPanel(null);
      afterPanel.current?.();
      afterPanel.current = null;
    },
  };
}
