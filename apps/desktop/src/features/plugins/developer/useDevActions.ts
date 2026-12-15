import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { pluginKeys } from '@/features/plugins/installed/usePlugins';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { DevInstall, DevPreview, DevStatus } from '@/ipc/types';
import { devKeys } from './devKeys';

/** Reads developer mode and the plugin list again once a change settled. */
function useSettle() {
  const cache = useQueryClient();
  return useCallback(
    () =>
      Promise.all([
        cache.invalidateQueries({ queryKey: devKeys.status, exact: true }),
        cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true }),
      ]),
    [cache],
  );
}

/** Changes one plugin of the cached status, ahead of the `plugin.devChanged` that confirms it. */
function patchDevPlugin(
  status: DevStatus | undefined,
  id: string,
  change: (plugin: DevStatus['plugins'][number]) => DevStatus['plugins'][number],
): DevStatus | undefined {
  if (!status) return status;
  return {
    ...status,
    plugins: status.plugins.map((plugin) => (plugin.id === id ? change(plugin) : plugin)),
  };
}

/**
 * Builds the plugin in a folder. A first build answers with its install panel, which stays in
 * the cache until it is installed or put away, even when the page that asked is gone.
 */
export function useDevBuild() {
  const client = useDaemon();
  const cache = useQueryClient();
  const settle = useSettle();
  return useMutation({
    mutationKey: devKeys.build,
    mutationFn: (folder: string) => client.call('plugin.devBuild', { folder }),
    onSuccess: (result) => {
      if (result.preview) cache.setQueryData<DevPreview | null>(devKeys.preview, result.preview);
    },
    onSettled: settle,
  });
}

/** The install panel a first build left, and putting it away. */
export function useDevPreview() {
  const cache = useQueryClient();
  const { data } = useQuery<DevPreview | null>({
    queryKey: devKeys.preview,
    queryFn: () => null,
    enabled: false,
    gcTime: Number.POSITIVE_INFINITY,
  });
  const dismiss = useCallback(
    () => cache.setQueryData<DevPreview | null>(devKeys.preview, null),
    [cache],
  );
  return { preview: data ?? null, dismiss };
}

/** The failed first build the person put away; it stays away until another build fails. */
export function useDismissedBuild() {
  const cache = useQueryClient();
  const { data } = useQuery<number | null>({
    queryKey: devKeys.dismissed,
    queryFn: () => null,
    enabled: false,
    gcTime: Number.POSITIVE_INFINITY,
  });
  const dismiss = useCallback(
    (build: number) => cache.setQueryData<number | null>(devKeys.dismissed, build),
    [cache],
  );
  return { dismissed: data ?? null, dismiss };
}

export function useDevCancel() {
  const client = useDaemon();
  return useMutation({ mutationFn: () => client.call('plugin.devCancel', null) });
}

/** Installs a build a preview or a plugin's `waiting` showed; answers once it runs. */
export function useDevInstall() {
  const client = useDaemon();
  const settle = useSettle();
  return useMutation({
    mutationFn: (install: DevInstall) => client.call('plugin.devInstall', install),
    onSettled: settle,
  });
}

export function useDevReload() {
  const client = useDaemon();
  const settle = useSettle();
  return useMutation({
    mutationFn: (plugin: string) => client.call('plugin.devReload', { plugin }),
    onSettled: settle,
  });
}

export function useDevAutoReload(onError?: (error: unknown) => void) {
  const client = useDaemon();
  const cache = useQueryClient();
  const settle = useSettle();
  return useMutation({
    mutationFn: (change: { plugin: string; enabled: boolean }) =>
      client.call('plugin.devSetAutoReload', change),
    onMutate: async ({ plugin, enabled }) => {
      await cache.cancelQueries({ queryKey: devKeys.status, exact: true });
      const before = cache.getQueryData<DevStatus>(devKeys.status);
      cache.setQueryData(
        devKeys.status,
        patchDevPlugin(before, plugin, (item) => ({ ...item, autoReload: enabled })),
      );
      return { before };
    },
    onError: (error, _change, context) => {
      if (context?.before) cache.setQueryData(devKeys.status, context.before);
      onError?.(error);
    },
    onSettled: settle,
  });
}

export function useDevRemove() {
  const client = useDaemon();
  const settle = useSettle();
  return useMutation({
    mutationFn: (remove: { plugin: string; deleteData: boolean }) =>
      client.call('plugin.devRemove', remove),
    onSettled: settle,
  });
}
