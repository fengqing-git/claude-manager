import { useMutationState } from '@tanstack/react-query';
import { useEffect, useMemo } from 'react';
import { create } from 'zustand';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { PluginProgress } from '../types';
import { storeKeys } from './storeKeys';

interface ProgressStore {
  bySlug: Readonly<Record<string, PluginProgress>>;
  set: (progress: PluginProgress) => void;
  clear: (slug: string) => void;
}

/** Installs and updates under way, so a card shows one the panel started and left. */
export const useProgressStore = create<ProgressStore>((set) => ({
  bySlug: {},
  set: (progress) => set((state) => ({ bySlug: { ...state.bySlug, [progress.slug]: progress } })),
  clear: (slug) =>
    set((state) => {
      if (!(slug in state.bySlug)) return state;
      const { [slug]: _, ...rest } = state.bySlug;
      return { bySlug: rest };
    }),
}));

export function useInstallProgress(slug: string): PluginProgress | undefined {
  return useProgressStore((state) => state.bySlug[slug]);
}

/** The start of every `pluginKeys.update(plugin)`, the 已安裝 page's key for an update. */
const UPDATES = ['plugins', 'update'] as const;

/**
 * What is under way, whoever started it: installs by slug, and updates by plugin id, the store's
 * and the 已安裝 page's alike. A report counts only while its work is, so one left by an update
 * that failed elsewhere shows nothing.
 */
export function useWorkUnderWay() {
  const installing = useMutationState({
    filters: { mutationKey: storeKeys.installs, status: 'pending' },
    select: (mutation) => String(mutation.options.mutationKey?.[2]),
  });
  const updating = useMutationState({
    filters: { mutationKey: UPDATES, status: 'pending' },
    select: (mutation) => String(mutation.options.mutationKey?.[2]),
  });
  return useMemo(
    () => ({ installing: new Set(installing), updating: new Set(updating) }),
    [installing, updating],
  );
}

/** Follows the background service's progress reports while a store page is open. */
export function useInstallProgressFeed(): void {
  const client = useDaemon();
  useEffect(
    () =>
      client.subscribe((event) => {
        if (event.event === 'plugin.progress') useProgressStore.getState().set(event.data);
        if (event.event === 'plugin.changed') {
          const { bySlug, clear } = useProgressStore.getState();
          for (const plugin of event.data.plugins) {
            if (plugin.slug in bySlug && plugin.state !== 'starting') clear(plugin.slug);
          }
        }
      }),
    [client],
  );
}

/** How far along, from 0 to 1; the download is most of the wait. */
export function progressShare(progress: PluginProgress | undefined): number | undefined {
  if (!progress) return undefined;
  switch (progress.phase) {
    case 'downloading':
      return progress.totalBytes > 0 ? (progress.receivedBytes / progress.totalBytes) * 0.8 : 0;
    case 'verifying':
      return 0.84;
    case 'unpacking':
      return 0.9;
    case 'preparing':
      return 0.95;
    case 'starting':
      return 0.98;
  }
}
