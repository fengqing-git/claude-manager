// A conversation the background service made a host for, a phone's or a plugin's, goes back to
// it when the tab that took it up closes: the host gets the record it was made with again.
import { toApiError } from '@/ipc/errors';
import type { ApiError, ChatHost, ChatRecord } from '@/ipc/types';
import type { HostClient } from './chatHosts';

/**
 * Gives the host back with `record`, once more over a revision another window wrote meanwhile.
 * `refused` hears why the service would not take it back.
 */
export async function giveBack(
  client: HostClient,
  host: ChatHost,
  record: ChatRecord,
  refused?: (error: ApiError) => void,
): Promise<boolean> {
  let revision = host.revision;
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      await client.call('chatHost.update', { host: host.id, record, revision });
      return true;
    } catch (error) {
      const failed = toApiError(error);
      if (failed.code !== 'conflict') {
        refused?.(failed);
        return false;
      }
      const hosts = await client
        .call('chatHost.list', { instance: host.instance })
        .catch(() => [] as ChatHost[]);
      const now = hosts.find((other) => other.id === host.id);
      if (!now) return false;
      revision = now.revision;
    }
  }
  return false;
}
