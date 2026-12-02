import { useChatStore } from '@/features/claudeChat/chatStore';
import { detachedPortSettled } from '@/features/claudeChat/viewer/daemonAsk';
import type { ChatHost, ChatRecord } from '@/ipc/types';
import { type HostClient, isRoleRunning, releaseChatHost } from './chatHosts';
import { forgetHostRecord, hostRecordOf, readHostRecord } from './hostRecord';
import { giveBackToPhone } from './phoneHandBack';

function end(client: HostClient, host: string): void {
  void client.call('chatHost.end', { host }).catch(() => {});
}

/** Says in the record that the tab was closed, so a relaunch meanwhile never brings it back. */
function markClosing(client: HostClient, host: ChatHost): void {
  const record = readHostRecord(host.record);
  if (!record) return;
  const closing = { ...record, tab: { ...record.tab, isClosing: true as const } };
  void client
    .call('chatHost.update', {
      host: host.id,
      record: closing as unknown as ChatRecord,
      revision: host.revision,
    })
    .catch(() => {});
}

/**
 * Ends a closed chat tab's host: its programs, its record and its pictures. A conversation the
 * phone started and the tab took up goes back to the phone instead, still running, unless the
 * person ends it there and then.
 */
export function endChatHost(tabId: string): void {
  const isFromPhone = hostRecordOf(tabId)?.origin === 'phone';
  const chat = useChatStore.getState().chats[tabId];
  const title = chat?.cliTitle?.title ?? chat?.title ?? null;
  const held = releaseChatHost(tabId);
  forgetHostRecord(tabId);
  if (!held) return;
  const { host, client } = held;
  if (isFromPhone && host.engine === 'daemon' && isRoleRunning(host.terminal)) {
    giveBackToPhone(client, host, title, () => end(client, host.id));
    return;
  }
  // A worktree is being removed through the conversation: its host goes once that is done.
  const removal = detachedPortSettled(tabId);
  if (!removal) {
    end(client, host.id);
    return;
  }
  markClosing(client, host);
  void removal.then(() => end(client, host.id));
}
