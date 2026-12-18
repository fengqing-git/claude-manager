import { useSyncExternalStore } from 'react';
import { type Availability, availabilityOf } from '@/features/plugins/frame/availability';
import { mainPlacement, type ShowPluginPage } from '@/features/plugins/frame/openPlugin';
import type { InstalledPlugin, PluginPlacement } from '@/ipc/types';

let opener: ShowPluginPage | null = null;
const listeners = new Set<() => void>();

function changed(): void {
  for (const listener of listeners) listener();
}

/**
 * How a click on a plugin's notification shows the plugin's page: whatever shows plugins' pages
 * provides it. Returns the undo, for when that goes away.
 */
export function providePluginPageOpener(next: ShowPluginPage): () => void {
  opener = next;
  changed();
  return () => {
    if (opener !== next) return;
    opener = null;
    changed();
  };
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The opener, while something provides one: a notification without it opens nothing. */
export function usePluginPageOpener(): ShowPluginPage | null {
  return useSyncExternalStore(
    subscribe,
    () => opener,
    () => null,
  );
}

/** Where a plugin's pages don't open: it is gone, turned off, or stopped by Claude Manager. */
const CLOSED: ReadonlySet<Availability> = new Set(['missing', 'disabled', 'blocked']);

/**
 * The page a click on one of `plugin`'s notifications opens: the one "Open" shows, or else the
 * page the notification names; none while the plugin is gone, off, or stopped by Claude Manager,
 * nor a floating window's, which only the plugin opens.
 */
export function noticePlacement(
  plugin: InstalledPlugin | undefined,
  page: string | null | undefined,
): PluginPlacement | null {
  if (!plugin || CLOSED.has(availabilityOf(plugin))) return null;
  return (
    mainPlacement(plugin) ??
    plugin.placements.find((placement) => placement.id === page && !placement.floating) ??
    null
  );
}

/** Opens what a click on one of `plugin`'s notifications opens; answers whether it opened one. */
export function openNoticePage(
  plugin: InstalledPlugin | undefined,
  page: string | null | undefined,
): boolean {
  const placement = noticePlacement(plugin, page);
  if (!plugin || !placement || !opener) return false;
  opener(plugin, placement);
  return true;
}
