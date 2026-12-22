import { useNavigate } from '@tanstack/react-router';
import { mainPlacement, useShowPluginPage } from '@/features/plugins/frame/openPlugin';
import { useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import type { InstalledPlugin, PluginPlacement } from '@/ipc/types';
import { useOnce } from './useOnce';

/**
 * The page 「開啟」 shows, or else the one named. None of a plugin that is off or that Claude
 * Manager stopped, nor one that floats, which only the plugin opens.
 */
export function pageToShow(plugin: InstalledPlugin, page?: string): PluginPlacement | null {
  if (!plugin.enabled || plugin.blocked) return null;
  const named = plugin.placements.find(({ id, floating }) => id === page && !floating);
  return mainPlacement(plugin) ?? named ?? null;
}

/** A plugin's page, or the plugins' settings when it is gone or has none to show. */
export function PluginPlace({ plugin: id, page }: { plugin: string; page?: string }) {
  const navigate = useNavigate();
  const show = useShowPluginPage();
  const { data: installed } = useInstalledPlugins();
  useOnce(
    installed
      ? () => {
          const plugin = installed.plugins.find((each) => each.id === id);
          const placement = plugin && pageToShow(plugin, page);
          if (placement) show(plugin, placement);
          else void navigate({ to: '/settings/$section', params: { section: 'plugins' } });
        }
      : null,
  );
  return null;
}
