// Pages of Claude Code's own prompt history for a tab's conversation, as the daemon reads them in
// the account's Linux (`chat.promptHistory`): the prompts sent in the folder its `claude` runs
// in, from the terminal and from this box alike, newest first.
import type { PromptHistoryPage } from '@/gen/proto';
import { sessionFolder } from '../mention/fileList';
import { linkOf } from '../viewer/daemonLink';

const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const MAX_FOLDER_BYTES = 4096;

function isFolder(folder: string | null): folder is string {
  if (folder === null) return false;
  return (
    folder.startsWith('/') &&
    !folder.split('/').includes('..') &&
    !/\p{Cc}/u.test(folder) &&
    new TextEncoder().encode(folder).length <= MAX_FOLDER_BYTES
  );
}

/** The page `after` names, or the first; null when the tab's history can't be read. */
export async function loadPage(
  tabId: string,
  after: string | null,
): Promise<PromptHistoryPage | null> {
  const link = linkOf(tabId);
  const folder = sessionFolder(tabId);
  if (!link || !isFolder(folder)) return null;
  const { session } = link.chat;
  try {
    return await link.client.call('chat.promptHistory', {
      instance: link.instance,
      folder,
      ...(SESSION_ID.test(session) ? { session } : {}),
      ...(after === null ? {} : { after }),
    });
  } catch {
    return null;
  }
}
