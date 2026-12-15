import type { InstalledPlugin } from '@/ipc/types';

/** What a plugin loaded from a folder runs as; the store never gives a slug this form. */
export const DEV_SLUG_PREFIX = 'dev--';

/** The slug people see: a plugin loaded from a folder shows the one its manifest has. */
export function shownSlug(plugin: Pick<InstalledPlugin, 'slug' | 'dev'>): string {
  return plugin.dev?.slug ?? manifestSlug(plugin.slug);
}

/** A runtime slug without the developer mode prefix. */
export function manifestSlug(slug: string): string {
  return slug.startsWith(DEV_SLUG_PREFIX) ? slug.slice(DEV_SLUG_PREFIX.length) : slug;
}

export function isDevPlugin(plugin: Pick<InstalledPlugin, 'dev'>): boolean {
  return plugin.dev !== undefined;
}
