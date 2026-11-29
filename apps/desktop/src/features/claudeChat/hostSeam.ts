// Where the tab side (features/terminal) and the chat side meet over the chat hosts the daemon
// holds (docs/daemon-chat/hosting.md). The tab side keeps each tab's record and puts tabs back
// from `chatHost.list`; it installs this seam once, and from then on a chat tab's bridge starts
// held, its record keeps what the chat needs, and a tab put back rebuilds its conversation from
// its bridge's log. Until it is installed, chat tabs run as they always have.
//
// For the tab side:
// - Create a tab's host before its bridge starts: `hostOf` names it from then on, and
//   `startChatBridge` starts the bridge in it. A tab whose host is not there yet starts an
//   ordinary bridge.
// - Tell `onHostRestored` of every chat tab put back before its view mounts. A live host whose
//   terminal role never started gets `claude`'s arguments from `startChatBridge`, as a new tab
//   does: the call resolves once the rejoined bridge is ready.
// - Messages that waited go once the tab's phase is `ready` and the turn allows.
// - Before quitting, call `flushChatRecords`, then write the records out.
// - A tab moving to a new host waits on `handOverHost` before the old one ends.
import type { DaemonClient } from '@/ipc/client';
import type { ChatHost } from '@/ipc/types';
import type { BridgeClient } from './bridgeStream';
import { startRecordSync } from './hosting/recordSync';
import { setSeam } from './hosting/seamState';
import { restoreHost } from './rehydrate';

export { selectWaitingMessageCount } from './chatStore';
export { hostEndedKey, hostEndedOf } from './hosting/hostEnded';
export { flushChatRecords, handOverHost } from './hosting/recordSync';

export type HostClient = BridgeClient & Pick<DaemonClient, 'call'>;

export interface HostSeam {
  /** The chat part of the tab's record, as last written or as the host kept it; any value. */
  recordOf(tabId: string): unknown;
  /**
   * Replaces the chat part of the tab's record. The tab side waits about a second for more
   * before writing; `immediate` writes now.
   */
  patchRecord(tabId: string, value: unknown, options?: { immediate?: boolean }): void;
  /** Hears each chat tab put back, with its host as `chatHost.list` gave it; returns the unsubscribe. */
  onHostRestored(listener: (tabId: string, host: ChatHost) => void): () => void;
  /** The host that holds the tab's programs; null while it has none. */
  hostOf(tabId: string): string | null;
  /** Starts and watches held bridges, and keeps waiting messages' pictures on their host. */
  client: HostClient;
  /** This app's version: a host another version made is carried on, not watched again. */
  appVersion?: string;
}

/** Installs the seam; returns what takes it out again. */
export function installHostSeam(seam: HostSeam): () => void {
  setSeam(seam);
  const stopSync = startRecordSync(seam);
  const stopRestore = seam.onHostRestored((tabId, host) => restoreHost(tabId, host));
  return () => {
    stopRestore();
    stopSync();
    setSeam(null);
  };
}
