// A conversation the phone started and a tab took up goes back to the phone when the tab
// closes: the background service runs it on as its own again (`phone_hosts.rs`), the list
// still shows it, and the notice that says so lets the person end it there and then.
import { i18n } from '@/i18n';
import { toApiError } from '@/ipc/errors';
import type { ChatHost, ChatRecord } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import type { HostClient } from './chatHosts';

/** The record the background service gives a host it makes for a phone. */
export const PHONE_RECORD: ChatRecord = { madeFor: 'phone' };

export function isMadeForPhone(record: ChatRecord): boolean {
  return record.madeFor === 'phone';
}

/** Gives the host back, once more over a revision another window wrote meanwhile. */
async function giveBack(client: HostClient, host: ChatHost): Promise<boolean> {
  let revision = host.revision;
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      await client.call('chatHost.update', { host: host.id, record: PHONE_RECORD, revision });
      return true;
    } catch (error) {
      if (toApiError(error).code !== 'conflict') return false;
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

/** The tab is gone; its conversation goes on for the phone, as the notice says. */
export function giveBackToPhone(
  client: HostClient,
  host: ChatHost,
  title: string | null,
  endIt: () => void,
): void {
  void giveBack(client, host).then((isGiven) => {
    if (!isGiven) return;
    showToast({
      title: i18n.t('sidebar.phone.handedBack.title'),
      description: title
        ? i18n.t('sidebar.phone.handedBack.body', { title })
        : i18n.t('sidebar.phone.handedBack.bodyUntitled'),
      action: { label: i18n.t('sidebar.phone.handedBack.end'), onAction: endIt },
    });
  });
}
