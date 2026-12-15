import type { InstalledPlugin, PluginPlacement } from '@/ipc/types';
import { openWindow } from './shell';

/** The shell's limit on a window title (src-tauri plugin_windows). */
const MAX_TITLE_CHARS = 120;

// Control characters, bidirectional overrides and isolates: a title is one plain line.
// biome-ignore lint/suspicious/noControlCharactersInRegex: these are what it removes
const UNSHOWN = /[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/g;

/** A window title from someone else's words: one plain line, within the shell's limit. */
export function windowTitle(plugin: InstalledPlugin, placement: PluginPlacement): string {
  const page = placement.title.replace(UNSHOWN, '').trim();
  const name = plugin.name.replace(UNSHOWN, '').trim();
  const title = !page || page === name ? name : name ? `${page} – ${name}` : page;
  return [...(title || plugin.slug)].slice(0, MAX_TITLE_CHARS).join('');
}

/** Opens a plugin's `window` page, or brings it forward. */
export function openPluginWindow(plugin: InstalledPlugin, placement: PluginPlacement) {
  return openWindow({
    plugin: plugin.id,
    slug: plugin.slug,
    page: placement.id,
    title: windowTitle(plugin, placement),
  });
}

/** The address of a plugin's sidebar page. */
export function pluginPagePath(plugin: InstalledPlugin, placement: PluginPlacement): string {
  return `/plugins/${encodeURIComponent(plugin.slug)}/${encodeURIComponent(placement.id)}`;
}
