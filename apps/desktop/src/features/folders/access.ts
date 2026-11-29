import type { FolderTaskShare, FolderView, InstanceId } from '@/ipc/types';

type Access = Pick<FolderView, 'instances' | 'readOnly'>;

/** Whether the account sees the folder and may change it. */
export function canWrite(folder: Access, id: InstanceId): boolean {
  return folder.instances.includes(id) && !folder.readOnly.includes(id);
}

/** The accounts that may change the folder, in the folder's order. */
export function writersOf(folder: Access): InstanceId[] {
  return folder.instances.filter((id) => !folder.readOnly.includes(id));
}

/** Shared with someone, yet every one of them only reads it. */
export function isReadOnlyForAll(folder: Access): boolean {
  return folder.instances.length > 0 && writersOf(folder).length === 0;
}

/**
 * What a collaboration task did to the account's access, while the account still sees the
 * folder: shared it, or let it change a folder it only read.
 */
export function taskShareOf(
  folder: Pick<FolderView, 'instances' | 'sharedForTasks'>,
  id: InstanceId,
): FolderTaskShare | undefined {
  if (!folder.instances.includes(id)) return undefined;
  return folder.sharedForTasks?.find((share) => share.instance === id);
}
