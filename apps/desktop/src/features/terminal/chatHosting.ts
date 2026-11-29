// Joins the chat view to the chat hosts this side keeps (docs/daemon-chat/hosting.md): the chat
// part of each held tab's record goes in and out through here, tabs put back are told to the chat
// view, and a tab that moves to a new host takes its pictures along before the old one ends.
import {
  flushChatRecords,
  type HostClient,
  handOverHost,
  installHostSeam,
} from '@/features/claudeChat/hostSeam';
import { chatHostOf } from './chatHosts';
import { flushHostRecords, hostRecordOf, patchHostRecord } from './hostRecord';
import { onHostRestored } from './hostRestore';
import { onHostReplaced } from './hostStart';

/** Saving what waits never holds quitting up for longer than this. */
const SAVE_TIMEOUT_MS = 2000;

/**
 * Installs the seam once, as the window starts and before any tab is put back or started: from
 * then on a chat tab's bridge starts held, and its record keeps what the chat needs. Returns what
 * takes it out again.
 */
export function installChatHosting(client: HostClient, appVersion: string): () => void {
  const uninstall = installHostSeam({
    recordOf: (tabId) => hostRecordOf(tabId)?.chat,
    patchRecord: (tabId, value, options) => {
      void patchHostRecord(tabId, 'chat', value, options);
    },
    onHostRestored,
    hostOf: (tabId) => chatHostOf(tabId)?.id ?? null,
    client,
    appVersion,
  });
  const stopMoves = onHostReplaced((tabId, _previous, next) => handOverHost(tabId, next.id));
  return () => {
    stopMoves();
    uninstall();
  };
}

/** Before the app quits: what every held tab has waiting, written to its host. */
export async function saveHeldChats(): Promise<void> {
  flushChatRecords();
  let timer: ReturnType<typeof setTimeout> | undefined;
  await Promise.race([
    flushHostRecords(),
    new Promise<void>((resolve) => {
      timer = setTimeout(resolve, SAVE_TIMEOUT_MS);
    }),
  ]);
  clearTimeout(timer);
}
