// Where the tab side (features/terminal) and the chat side meet over the chat hosts the daemon
// holds (docs/daemon-chat/hosting.md). The tab side keeps each tab's record and puts tabs back
// from `chatHost.list`; it installs this seam once, and from then on a chat tab's record keeps
// what only this window knows of its conversation, and a tab put back gets it back.
//
// For the tab side:
// - Create a tab's host before its conversation starts: `hostOf` names it from then on.
// - Tell `onHostRestored` of every chat tab put back before its view mounts.
// - Before quitting, call `flushChatRecords`, then write the records out.
// - A tab moving to a new host waits on `handOverHost` before the old one ends.
import type { DaemonClient } from '@/ipc/client';
import type { ChatHost } from '@/ipc/types';
import { startRecordSync } from './hosting/recordSync';
import { restoreHost } from './hosting/restoreChat';
import { setSeam } from './hosting/seamState';

export { hostEndedKey, hostEndedOf } from './hosting/hostEnded';
export { flushChatRecords, handOverHost } from './hosting/recordSync';

export type HostClient = Pick<DaemonClient, 'call'>;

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
  /** Keeps waiting messages' pictures on their host. */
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
