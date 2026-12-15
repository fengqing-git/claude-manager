// What a plugin is called wherever the app names it: in the app's language, as the installed list
// has it (`plugin.list`, named by the daemon); only one no longer installed goes by the name a
// record kept from when it acted, else by its slug.
import { useCallback, useEffect } from 'react';
import { create } from 'zustand';
import type { InstalledPlugin, PluginActor } from '@/ipc/types';
import { nestQuotes, wrapperIn } from '@/lib/quotes';
import { useInstalledPlugins } from './installed/usePlugins';

type Named = Pick<InstalledPlugin, 'id' | 'name'>;

/** The name to show for `plugin`, given the plugins installed now. */
export function shownPluginName(
  plugin: PluginActor,
  installed: readonly Named[] | undefined,
): string {
  const found = plugin.id ? installed?.find((entry) => entry.id === plugin.id) : undefined;
  return found?.name.trim() || plugin.name.trim() || plugin.slug;
}

/** `name` going between the quotes `phrase` puts around it: 「」 inside 「」 step down to 『』. */
export function quotedIn(phrase: string, name: string): string {
  return nestQuotes(name, wrapperIn(phrase));
}

/** The installed plugins as last listed, for words put together outside a component. */
const useInstalledNames = create<{ installed: readonly Named[] | undefined }>(() => ({
  installed: undefined,
}));

/**
 * Keeps the names current with the installed list, which the daemon sends again in the app's
 * language when it changes: once, where the app is laid out behind the gate.
 */
export function useKeepPluginNames(): void {
  const { data } = useInstalledPlugins();
  const plugins = data?.plugins;
  useEffect(() => {
    if (plugins) useInstalledNames.setState({ installed: plugins });
  }, [plugins]);
}

/** Names plugins, again whenever the installed list changes; cheap enough for every row. */
export function usePluginNames(): (plugin: PluginActor) => string {
  const installed = useInstalledNames((state) => state.installed);
  return useCallback((plugin: PluginActor) => shownPluginName(plugin, installed), [installed]);
}

/** `plugin`'s name as of the installed list last seen, for words put together outside React. */
export function pluginNameNow(plugin: PluginActor): string {
  return shownPluginName(plugin, useInstalledNames.getState().installed);
}

/** Forgets the list; for tests. */
export function forgetPluginNames(): void {
  useInstalledNames.setState({ installed: undefined });
}
