import { useChatStore } from '@/features/claudeChat/chatStore';
import { detachedPortSettled } from '@/features/claudeChat/viewer/daemonAsk';
import type { ChatHost, ChatRecord } from '@/ipc/types';
import { type HostClient, isRoleRunning, releaseChatHost, watchChatHost } from './chatHosts';
import { forgetHostRecord, hostRecordOf, readHostRecord } from './hostRecord';
import { giveBackToPhone } from './phoneHandBack';
import { useTerminalStore } from './terminalStore';

/** Removing a worktree through a closed tab's bridge takes seconds; this is past any of them. */
const BRIDGE_GRACE_MS = 5 * 60_000;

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
 * Ends a closed chat tab's host: both its programs, its record and its pictures. A bridge that
 * still runs may be removing the tab's worktree; the host ends once the bridge lets go. A
 * conversation the phone started and the tab took up goes back to the phone instead, still
 * running, unless the person ends it there and then.
 */
export function endChatHost(tabId: string): void {
  // Another window watches it: this one has no bridge to remove a worktree through.
  const isTakenOver = useTerminalStore.getState().tabs[tabId]?.held?.kind === 'takenOver';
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
  if (host.engine === 'daemon') {
    // The daemon holds the bridge: the host ends once a worktree removal through it is done.
    const removal = detachedPortSettled(tabId);
    if (removal) void removal.then(() => end(client, host.id));
    else end(client, host.id);
    return;
  }
  if (!isRoleRunning(host.bridge) || isTakenOver) {
    end(client, host.id);
    return;
  }
  markClosing(client, host);
  const finish = () => {
    stop();
    clearTimeout(timer);
    end(client, host.id);
  };
  const stop = watchChatHost(host.id, (now) => {
    if (now === null) {
      stop();
      clearTimeout(timer);
    } else if (!isRoleRunning(now.bridge)) finish();
  });
  const timer = setTimeout(finish, BRIDGE_GRACE_MS);
}
