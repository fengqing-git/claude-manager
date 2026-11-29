// Where a sub-session works: a folder Claude names, or else where the parent conversation works
// now (a worktree it moved into), not where its tab opened. Either must be the parent's own
// folder or one shared with the account.
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { hostPath } from '../fileLinks';
import { mayWorkIn } from './accountFolders';
import type { StartRequest } from './subSessionModel';

/** A Linux folder as this computer names it, if a sub-session of `parent` may work there. */
function allowedFolder(parent: TerminalTab, guest: string): string | null {
  const folder = hostPath(guest, parent.cwd).replace(/[\\/]+$/, '') || '/';
  return mayWorkIn(parent.slot, folder, parent.cwd) ? folder : null;
}

/** The folder a sub-session would work in, as this computer names it; null when it may not. */
export function folderFor(parent: TerminalTab, request: StartRequest): string | null {
  if (request.folder !== null) return allowedFolder(parent, request.folder);
  const current = useChatStore.getState().chats[parent.id]?.sessionCwd;
  return current ? allowedFolder(parent, current) : parent.cwd;
}
