import { useNavigate } from '@tanstack/react-router';
import { useCallback } from 'react';
import type { InstalledPlugin, PluginPlace, PluginPlacement } from '@/ipc/types';
import { openPluginWindow } from './windows';

/** Where "Open" looks for a plugin's page: a page of its own first, then its window. */
const OPEN_ORDER: readonly PluginPlace[] = [
  'sidebar',
  'window',
  'settings',
  'crewPanel',
  'toolbar',
];

/** The page "Open" shows of `plugin`, or null when it has none the person can open. */
export function mainPlacement(plugin: InstalledPlugin): PluginPlacement | null {
  for (const place of OPEN_ORDER) {
    const found = plugin.placements.find(
      (placement) => placement.place === place && !placement.floating,
    );
    if (found) return found;
  }
  return null;
}

/** Whether "Open" is offered: the plugin is on, Claude Manager didn't stop it, and it has a page. */
export function canOpenPlugin(plugin: InstalledPlugin): boolean {
  return plugin.enabled && plugin.blocked === null && mainPlacement(plugin) !== null;
}

/** Shows one of a plugin's pages. */
export type ShowPluginPage = (plugin: InstalledPlugin, placement: PluginPlacement) => void;

/**
 * Shows a plugin's page where it lives: its window, the plugins' settings, or otherwise its page
 * in the content area, a panel's or toolbar's page included.
 */
export function useShowPluginPage(): ShowPluginPage {
  const navigate = useNavigate();
  return useCallback(
    (plugin: InstalledPlugin, placement: PluginPlacement) => {
      switch (placement.place) {
        case 'window':
          // Its floating windows only the plugin opens.
          if (!placement.floating) void openPluginWindow(plugin, placement).catch(() => {});
          break;
        case 'settings':
          void navigate({ to: '/settings/$section', params: { section: 'plugins' } });
          break;
        default:
          void navigate({
            to: '/plugins/$slug/$page',
            params: { slug: plugin.slug, page: placement.id },
          });
      }
    },
    [navigate],
  );
}

/** Opens a plugin's main page, for the installed list's "Open". */
export function useOpenPlugin(): (plugin: InstalledPlugin) => void {
  const show = useShowPluginPage();
  return useCallback(
    (plugin: InstalledPlugin) => {
      const placement = mainPlacement(plugin);
      if (placement) show(plugin, placement);
    },
    [show],
  );
}

/** "Open" for one installed plugin, or nothing when it can't be opened now. */
export function usePluginOpener(plugin: InstalledPlugin | undefined): (() => void) | undefined {
  const open = useOpenPlugin();
  return plugin && canOpenPlugin(plugin) ? () => open(plugin) : undefined;
}
