// The files `@` offers: the bridge lists the session's folder (`files.py`); nothing it says is
// trusted, and a listed path only ever becomes text in the draft.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ask } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { folderOf as tabFolder } from '../chatTabs';
import { guestFolder, guestPath } from '../fileLinks';
import { isMentionSafe } from './mentions';

export interface FileEntry {
  /** Relative to the session's folder, `/` between segments; a folder's ends in `/`. */
  path: string;
  isDir: boolean;
}

export interface FileList {
  entries: readonly FileEntry[];
  /** The folder held more than the bridge would list. */
  isPartial: boolean;
}

const ASKED = 24;
const SHOWN = 12;
const MAX_QUERY_CHARS = 200;
const MAX_ROOT_CHARS = 4096;
const ANSWER_WAIT_MS = 5000;

/** The session's folder in Linux: the last `cwd` event, else `guestFolder(tab.cwd)`. */
export function sessionFolder(tabId: string): string | null {
  const reported = useChatStore.getState().chats[tabId]?.sessionCwd ?? null;
  if (reported !== null) return guestPath(reported, '/') ?? reported;
  const cwd = useTerminalStore.getState().tabs[tabId]?.cwd ?? tabFolder(tabId)?.cwd;
  return cwd === undefined ? null : guestFolder(cwd);
}

/** Asks for 24, keeps the first 12 that are mention-safe; null when the bridge failed or 5 s passed. */
export async function listFiles(tabId: string, query: string): Promise<FileList | null> {
  const folder = sessionFolder(tabId);
  const root = folder?.startsWith('/') && folder.length <= MAX_ROOT_CHARS ? folder : null;
  const answer = await ask(
    tabId,
    {
      type: 'list_files',
      query: query.slice(0, MAX_QUERY_CHARS),
      ...(root === null ? {} : { root }),
      limit: ASKED,
    },
    ANSWER_WAIT_MS,
  );
  if (answer?.type !== 'files') return null;
  return {
    entries: answer.entries.filter((entry) => isMentionSafe(entry.path)).slice(0, SHOWN),
    isPartial: answer.isPartial,
  };
}
