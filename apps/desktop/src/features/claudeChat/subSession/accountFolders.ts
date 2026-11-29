// The folders each account may work in, as the folder list last read them: where a sub-session
// may be started. The list names every account's folders at once, so each account's stay known
// while another is on screen. An account whose folders were never read may only start one in its
// parent's folder.
import type { FolderView, InstanceView } from '@/ipc/types';
import { isWithin } from '@/lib/paths';

const shared = new Map<number, readonly string[]>();

/** The folders shared with the account, its "This computer" one included. */
export function foldersOf(folders: readonly FolderView[], instanceId: string): string[] {
  return folders
    .filter(
      (folder) =>
        folder.state === 'ok' &&
        (folder.instances.includes(instanceId) || folder.workspaceOf === instanceId),
    )
    .map((folder) => folder.path);
}

export function setAccountFolders(slot: number, paths: readonly string[] | null): void {
  if (paths === null) shared.delete(slot);
  else shared.set(slot, paths);
}

/** Notes every account's folders from one reading of the list. */
export function noteAccountFolders(
  folders: readonly FolderView[],
  views: readonly InstanceView[],
): void {
  for (const { instance } of views) {
    setAccountFolders(instance.slot, foldersOf(folders, instance.id));
  }
}

/** Whether a sub-session of a conversation in `parentCwd` may work in `folder`. */
export function mayWorkIn(slot: number, folder: string, parentCwd: string): boolean {
  if (isWithin(folder, parentCwd)) return true;
  return (shared.get(slot) ?? []).some((path) => isWithin(folder, path));
}
