// A held tab on the daemon's engine put back after the app came back (`stage2.md`, 第 1 階段的
// record): what only this window knew comes back from the record (the box, the pane, a rewind
// half done, what waited to go in on another's behalf), and the conversation itself comes from the
// daemon's watch. A host that ended leaves the tab to carry on with a resume, on the engine the
// switch picks then.
import type { ChatHost } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { isEndedBy, noteHostEnded } from '../hosting/hostEnded';
import { putBackDraft, putBackInBox, putBackOutbox, waitingFromRecord } from '../hosting/putBack';
import type { HostSeam } from '../hostSeam';
import { logChatTab } from '../sessionLog';
import { restoreView } from './daemonFollow';
import { readDaemonRecord } from './daemonRecord';
import { noteEngine } from './engineSwitch';

function endOf(host: ChatHost, seam: HostSeam): string | null {
  if (host.state.kind === 'ended') return host.state.endedBy;
  if (seam.appVersion !== undefined && host.appVersion !== seam.appVersion) {
    return 'daemon_restarted';
  }
  const terminal = host.terminal?.state.kind;
  return terminal === 'exited' || terminal === 'failed' ? 'exited' : null;
}

export function restoreDaemonRecord(tabId: string, host: ChatHost, seam: HostSeam): void {
  // Still in this window: what it holds stands, and the watch catches up by itself.
  const isHere = useChatStore.getState().chats[tabId] !== undefined;
  const { record, waiting } = readDaemonRecord(seam.recordOf(tabId));
  const endedBy = endOf(host, seam);
  if (endedBy !== null) {
    if (isEndedBy(endedBy)) noteHostEnded(tabId, endedBy);
    logChatTab(tabId, "a chat tab's conversation ended while the app was away", { endedBy });
    if (isHere) return;
    putBackDraft(tabId, record.draft);
    putBackOutbox(tabId, record.outbox);
    if (waiting.length > 0) {
      void waitingFromRecord(tabId, host.id, seam.client, waiting, false).then((back) =>
        putBackInBox(tabId, back),
      );
    }
    return;
  }
  noteEngine(tabId, 'daemon');
  if (isHere) return;
  putBackDraft(tabId, record.draft);
  putBackOutbox(tabId, record.outbox);
  restoreView(tabId, { pane: record.pane, rewind: record.rewind });
}
