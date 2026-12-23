import {
  type QueryClient,
  useIsMutating,
  useMutation,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query';
import { useState } from 'react';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { InstalledPlugin, InstalledPlugins, InstanceId, PluginProgress } from '@/ipc/types';

export const pluginKeys = {
  list: ['plugins', 'list'] as const,
  logs: (plugin: string) => ['plugins', 'logs', plugin] as const,
  icon: (plugin: string, version: string) => ['plugins', 'icon', plugin, version] as const,
  update: (plugin: string) => ['plugins', 'update', plugin] as const,
};

/** The plugins on this computer: the daemon's own records, so they show offline too. */
export function useInstalledPlugins() {
  const client = useDaemon();
  const cache = useQueryClient();
  useDaemonEvents((event) => {
    if (event.event === 'plugin.changed') {
      // An answer still on its way is older than this event.
      void cache.cancelQueries({ queryKey: pluginKeys.list, exact: true }, { revert: false });
      cache.setQueryData(pluginKeys.list, event.data);
    } else if (event.event === 'snapshot') {
      void cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true });
    }
  });
  return useQuery({
    queryKey: pluginKeys.list,
    queryFn: () => client.call('plugin.list', null),
  });
}

/** How many plugins are installed and how many have a newer version, for the page's header. */
export function useInstalledSummary(): { installed: number; updates: number } | undefined {
  const { data } = useInstalledPlugins();
  if (!data) return undefined;
  return {
    installed: data.plugins.length,
    updates: data.plugins.filter((plugin) => plugin.update !== null).length,
  };
}

/** Changes one plugin in the cached list, ahead of the `plugin.changed` that confirms it. */
function patchPlugin(
  cache: QueryClient,
  id: string,
  change: (plugin: InstalledPlugin) => InstalledPlugin,
): InstalledPlugins | undefined {
  const before = cache.getQueryData<InstalledPlugins>(pluginKeys.list);
  if (before) {
    cache.setQueryData<InstalledPlugins>(pluginKeys.list, {
      ...before,
      plugins: before.plugins.map((plugin) => (plugin.id === id ? change(plugin) : plugin)),
    });
  }
  return before;
}

/** Shows a change at once, puts the list back if the daemon refuses it, then reads it again. */
function useListMutation<Variables>(
  call: (variables: Variables) => Promise<unknown>,
  optimistic: (cache: QueryClient, variables: Variables) => InstalledPlugins | undefined,
  onError?: (error: unknown) => void,
) {
  const cache = useQueryClient();
  return useMutation({
    mutationFn: call,
    onMutate: async (variables: Variables) => {
      await cache.cancelQueries({ queryKey: pluginKeys.list, exact: true });
      return { before: optimistic(cache, variables) };
    },
    onError: (error, _variables, context) => {
      if (context?.before) cache.setQueryData(pluginKeys.list, context.before);
      onError?.(error);
    },
    onSettled: () => cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true }),
  });
}

export function useSetPluginEnabled(onError?: (error: unknown) => void) {
  const client = useDaemon();
  return useListMutation(
    (params: { plugin: string; enabled: boolean }) => client.call('plugin.setEnabled', params),
    (cache, { plugin, enabled }) =>
      patchPlugin(cache, plugin, (before) => ({
        ...before,
        enabled,
        state: enabled ? 'starting' : 'stopped',
      })),
    onError,
  );
}

export function useSetAutoUpdate(onError?: (error: unknown) => void) {
  const client = useDaemon();
  return useListMutation(
    (enabled: boolean) => client.call('plugin.setAutoUpdate', { enabled }),
    (cache, enabled) => {
      const before = cache.getQueryData<InstalledPlugins>(pluginKeys.list);
      if (before) cache.setQueryData(pluginKeys.list, { ...before, autoUpdate: enabled });
      return before;
    },
    onError,
  );
}

export function useSetPluginAccounts(onError?: (error: unknown) => void) {
  const client = useDaemon();
  return useListMutation(
    (params: { plugin: string; accounts: InstanceId[] }) =>
      client.call('plugin.setAccounts', params),
    (cache, { plugin, accounts }) =>
      patchPlugin(cache, plugin, (before) => ({ ...before, accounts })),
    onError,
  );
}

export function useSetPluginFolders(onError?: (error: unknown) => void) {
  const client = useDaemon();
  return useListMutation(
    (params: { plugin: string; folders: string[] }) => client.call('plugin.setFolders', params),
    (cache, { plugin, folders }) =>
      patchPlugin(cache, plugin, (before) => ({ ...before, folders })),
    onError,
  );
}

export function useRestorePlugin() {
  const client = useDaemon();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: (plugin: string) => client.call('plugin.restore', { plugin }),
    onSettled: () => cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true }),
  });
}

export function useCheckUpdates() {
  const client = useDaemon();
  const cache = useQueryClient();
  return useMutation({
    mutationFn: () => client.call('plugin.checkUpdates', null),
    onSuccess: (list) => cache.setQueryData(pluginKeys.list, list),
  });
}

/** The release it runs, told apart from another build of the same version. */
function releaseOf(plugin: InstalledPlugin): string {
  return `${plugin.version}+${plugin.build}`;
}

/** An update asked for: the release it started from, and the version it was to become. */
interface Attempt {
  from: string;
  to: string | null;
}

/**
 * Installs a plugin's newer version, with the progress the daemon reports meanwhile, of the
 * updates it starts by itself too. A failed update leaves the plugin on its version; the error
 * stays until dismissed, or until the plugin is updated or offered a newer version.
 */
export function usePluginUpdate(plugin: InstalledPlugin) {
  const client = useDaemon();
  const cache = useQueryClient();
  const [progress, setProgress] = useState<PluginProgress | null>(null);
  const mutationKey = pluginKeys.update(plugin.id);
  const mutation = useMutation({
    mutationKey,
    // What it was about, so a failure is told apart from what came since.
    mutationFn: (_attempt: Attempt) => client.call('plugin.update', { plugin: plugin.id }),
    onSettled: () => {
      setProgress(null);
      return cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true });
    },
  });
  useDaemonEvents((event) => {
    if (event.event === 'plugin.progress' && event.data.slug === plugin.slug) {
      setProgress(event.data);
    }
    if (event.event === 'plugin.changed') {
      const now = event.data.plugins.find((other) => other.id === plugin.id);
      if (!now?.updating) setProgress(null);
    }
  });
  // Asked for in this window, also when the row was filtered away since, or under way elsewhere.
  const isAskedFor = useIsMutating({ mutationKey }) > 0;
  const isUpdating = isAskedFor || plugin.updating === true;
  const failed = mutation.isError ? mutation.variables : null;
  const isPast =
    failed !== null &&
    (failed.from !== releaseOf(plugin) ||
      (plugin.update !== null && failed.to !== plugin.update.version));
  return {
    start: () => mutation.mutate({ from: releaseOf(plugin), to: plugin.update?.version ?? null }),
    cancel: () => {
      client.call('plugin.cancel', { slug: plugin.slug }).catch(() => undefined);
    },
    isUpdating,
    progress: isUpdating ? progress : null,
    /** Why the last attempt failed; `null` once the plugin was updated or offered a newer version. */
    error: isPast ? null : mutation.error,
    /** The version the failed attempt was for. */
    failedVersion: failed?.to ?? null,
    dismissError: () => mutation.reset(),
  };
}

export function usePluginLogs(plugin: string, isEnabled: boolean) {
  const client = useDaemon();
  return useQuery({
    queryKey: pluginKeys.logs(plugin),
    queryFn: () => client.call('plugin.logs', { plugin }),
    enabled: isEnabled,
    refetchOnMount: 'always',
  });
}

/**
 * The plugin's own icon, read from its package once per version. A plugin loaded from a folder
 * shows the default one: its version stays the same from build to build.
 */
export function usePluginIcon(plugin: InstalledPlugin) {
  const client = useDaemon();
  return useQuery({
    queryKey: pluginKeys.icon(plugin.id, plugin.version),
    queryFn: () => client.call('plugin.icon', { plugin: plugin.id }),
    enabled: plugin.dev === undefined,
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: Number.POSITIVE_INFINITY,
    retry: false,
    select: (image) => image.dataUrl,
  });
}
