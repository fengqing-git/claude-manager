import { useInstalledPlugins } from '@/features/plugins/installed';
import type { InstalledPlugin, PluginPlace, PluginPlacement } from '@/ipc/types';

// The plugins here and their pages, from the installed list (kept in step with
// `plugin.changed`). The list holds the blocklist state too, which reaches this computer without
// a sign-in.

export interface PlacedPage {
  plugin: InstalledPlugin;
  placement: PluginPlacement;
}

/**
 * Every page placed at `place`, in the order the plugins and their manifests list them. Not the
 * floating ones, which only the plugin opens.
 */
export function placedPages(
  plugins: readonly InstalledPlugin[] | undefined,
  place: PluginPlace,
): PlacedPage[] {
  return (plugins ?? []).flatMap((plugin) =>
    plugin.placements
      .filter((placement) => placement.place === place && !placement.floating)
      .map((placement) => ({ plugin, placement })),
  );
}

/** The pages at `place` of the plugins turned on. */
export function useEnabledPages(place: PluginPlace): PlacedPage[] {
  const { data } = useInstalledPlugins();
  return placedPages(
    data?.plugins.filter((plugin) => plugin.enabled),
    place,
  );
}

/** One plugin by its slug: undefined while the list loads, null when it isn't installed. */
export function usePluginBySlug(slug: string): InstalledPlugin | null | undefined {
  const { data, isError } = useInstalledPlugins();
  if (!data) return isError ? null : undefined;
  return data.plugins.find((plugin) => plugin.slug === slug) ?? null;
}
