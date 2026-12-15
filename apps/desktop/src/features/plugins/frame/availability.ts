import type { InstalledPlugin } from '@/ipc/types';

/**
 * Whether a plugin's page can show now, and if not, why: what the app explains in its place.
 * `missing`: removed, or not (yet) in the list.
 */
export type Availability =
  | 'ready'
  | 'starting'
  | 'missing'
  | 'disabled'
  | 'blocked'
  | 'stopped'
  | 'failed';

export function availabilityOf(plugin: InstalledPlugin | null | undefined): Availability {
  if (!plugin) return 'missing';
  // The store's blocklist reaches this computer without a sign-in, so it is told first.
  if (plugin.blocked) return 'blocked';
  if (!plugin.enabled) return 'disabled';
  switch (plugin.state) {
    case 'running':
      return 'ready';
    case 'starting':
      return 'starting';
    case 'failed':
      return 'failed';
    default:
      return 'stopped';
  }
}

/** What reloads an open page: another version of the plugin, as after an update. */
export function pageVersion(plugin: InstalledPlugin): string {
  return `${plugin.version}+${plugin.build}`;
}
