import { invoke } from '@tauri-apps/api/core';
import { apiError, DaemonError, toApiError } from '@/ipc/errors';
import { detectHost } from '@/lib/platform';

// The shell's commands for plugin pages (src-tauri/src/plugin_ui). Failures become DaemonErrors,
// as the shell's other commands do.

/** A plugin page to show in a window of its own; the shell keeps it as the window's identity. */
export interface PluginWindowPage {
  /** The plugin's store id. */
  plugin: string;
  slug: string;
  /** The placement's `id`. */
  page: string;
  /** The window's title, in the app's language. */
  title: string;
  /** Asked for by an official native plugin; this version opens an ordinary window. */
  floating?: boolean;
}

async function command<T>(name: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    throw new DaemonError(toApiError(error));
  }
}

/** The address a frame loads `entry` of `slug` from, with the one-time ticket for that load. */
export async function frameUrl(slug: string, entry: string): Promise<string> {
  if (detectHost() === 'tauri') return command<string>('plugin_frame_url', { slug, entry });
  if (!import.meta.env.DEV)
    throw new DaemonError(apiError('unavailable', 'plugin pages need the app'));
  const { previewFrameUrl } = await import('./preview');
  return previewFrameUrl(slug, entry);
}

/** Opens one of a plugin's pages in its own window, or brings that window forward. */
export async function openWindow(page: PluginWindowPage): Promise<void> {
  if (detectHost() === 'tauri') {
    await command<void>('plugin_window_open', { page });
    return;
  }
  // The browser preview has no other windows: it shows the page where the address points.
  const url = new URL(window.location.href);
  url.pathname = '/plugin.html';
  url.hash = '';
  url.search = new URLSearchParams({
    plugin: page.plugin,
    slug: page.slug,
    page: page.page,
  }).toString();
  window.open(url, '_blank', 'noopener');
}
