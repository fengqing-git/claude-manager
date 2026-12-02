// A chat tab put back after the app came back (docs/daemon-chat/hosting.md): the daemon runs its
// conversation, and only what this window knew comes back from the tab's record
// (`viewer/daemonRestore.ts`). A tab of the app's own engine from before this version had its
// conversation stop with the update: what was written and what waited go back in the box, and
// the tab carries the conversation on with a resume, on the daemon's engine.
import type { ChatHost } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { logChatTab } from '../sessionLog';
import { restoreDaemonRecord } from '../viewer/daemonRestore';
import { parseChatRecord } from './chatRecord';
import { isEndedBy, noteHostEnded } from './hostEnded';
import { putBackDraft, putBackInBox, putBackOutbox, waitingFromRecord } from './putBack';
import { currentSeam } from './seamState';

/** A chat tab the tab side put back, with its host as `chatHost.list` gave it. */
export function restoreHost(tabId: string, host: ChatHost): void {
  const seam = currentSeam();
  if (!seam) return;
  if (host.engine === 'daemon') {
    restoreDaemonRecord(tabId, host, seam);
    return;
  }
  const endedBy = host.state.kind === 'ended' ? host.state.endedBy : 'daemon_restarted';
  if (isEndedBy(endedBy)) noteHostEnded(tabId, endedBy);
  logChatTab(tabId, "a chat tab's conversation from before ended", { endedBy });
  // Still in this window, as when another window had it: what it holds stands.
  if (useChatStore.getState().chats[tabId] !== undefined) return;
  const record = parseChatRecord(seam.recordOf(tabId));
  putBackDraft(tabId, record.draft);
  putBackOutbox(tabId, record.outbox);
  void waitingFromRecord(tabId, host.id, seam.client, record.waiting, false).then((waiting) =>
    putBackInBox(tabId, waiting),
  );
}
