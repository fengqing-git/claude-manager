import type { DaemonClient } from './client';
import type { BrowserStatus, InstanceId } from './types';

/**
 * Shows the account's Google Chrome, with `url` when given. URLs stay in the pending login
 * request and the call, never in mutation or cache metadata.
 */
export async function openAccountBrowser(
  client: DaemonClient,
  instance: InstanceId,
  url?: string,
): Promise<BrowserStatus> {
  const status = await client.call('browser.open', { instance, ...(url ? { url } : {}) });
  if (status.instance !== instance) throw new Error('Browser response belongs to another account');
  return status;
}
