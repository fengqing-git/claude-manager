import type { QueryClient } from '@tanstack/react-query';
import type { DaemonClient } from './client';
import { queryKeys } from './queryKeys';
import type { BrowserStatus, InstanceId, InstanceView } from './types';

/** The Claude extension's page in the Chrome Web Store, opened in an account's own browser. */
export const CLAUDE_EXTENSION_URL =
  'https://chromewebstore.google.com/detail/claude/fcoeoabgfenejglbffodgkkbkcdhcgfn';

export function saveBrowserStatus(cache: QueryClient, status: BrowserStatus): void {
  cache.setQueryData<BrowserStatus | null>(queryKeys.browser(status.instance), status);
}

export function hydrateBrowsers(
  cache: QueryClient,
  instances: InstanceView[],
  browsers: BrowserStatus[],
): void {
  cache.setQueriesData<BrowserStatus | null>({ queryKey: queryKeys.browsers }, null);
  const known = new Set(instances.map((view) => view.instance.id));
  for (const status of browsers) {
    if (known.has(status.instance)) saveBrowserStatus(cache, status);
  }
  for (const instance of known) {
    if (!browsers.some((status) => status.instance === instance)) {
      void cache.invalidateQueries({ queryKey: queryKeys.browser(instance) });
    }
  }
}

/** URLs stay in the pending login request and the call, never in mutation/cache metadata. */
export async function openAccountBrowser(
  client: DaemonClient,
  cache: QueryClient,
  instance: InstanceId,
  url?: string,
): Promise<BrowserStatus> {
  const status = await client.call('browser.open', { instance, ...(url ? { url } : {}) });
  if (status.instance !== instance) throw new Error('Browser response belongs to another account');
  saveBrowserStatus(cache, status);
  return status;
}

export async function closeAccountBrowser(
  client: DaemonClient,
  cache: QueryClient,
  instance: InstanceId,
): Promise<BrowserStatus> {
  const status = await client.call('browser.close', { instance });
  if (status.instance !== instance) throw new Error('Browser response belongs to another account');
  saveBrowserStatus(cache, status);
  return status;
}
