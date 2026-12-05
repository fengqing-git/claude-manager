// What a drop of files onto the window becomes: what to attach, read from this computer where only
// a path came, and what a shared folder among it would be called in the words. Pure; the reading
// is arrivals.ts's, and the composer takes it from there.
import type { DroppedFile } from '@/ipc/client';
import { isWithin } from '@/lib/paths';
import { imageExtension, type NamedFile } from '../composerFiles';
import { guestFolder } from '../fileLinks';
import { isMentionSafe } from './mentions';

/** Why a dropped item is not in the box. */
export type DropRefusal = 'folder' | 'unsafeName' | 'link' | 'tooLarge' | 'unreadable';

/**
 * One item to attach: its bytes, or its path on this computer to read. A path in a shared folder
 * may turn out to be a folder, which is typed instead: `mention` is what `@` names then (relative
 * to the session's folder when inside it, else absolute), null if `@` can't carry it, which
 * `isUnsafeName` says.
 */
export type DropAttachment =
  | NamedFile
  | { name: string; path: string; mention: string | null; isUnsafeName: boolean };

export interface DropPlan {
  /** What to attach, in the drop's order. */
  attach: readonly DropAttachment[];
  /** More than `MAX_DROPPED_ITEMS` came: only the first were planned. */
  isCut: boolean;
}

export const MAX_DROPPED_ITEMS = 20;

/** Where the dropped path sits for the session: relative inside its folder, else absolute. */
function mentionPath(linux: string, folder: string | null): string {
  if (folder === null || folder === '/') return linux;
  const base = folder.replace(/\/+$/, '');
  return linux.startsWith(`${base}/`) ? linux.slice(base.length + 1) : linux;
}

/**
 * For each of the first 20 items: a photo the web view handed over is attached, as a paste would;
 * so is anything else it handed over without a path, as a browser does; what came by its path is
 * read from this computer and attached, a copy, from a shared folder too. `sharedFolders`: this
 * computer's paths of the folders shared with this account that are in working order; `folder`:
 * the session's folder in Linux.
 */
export function planDrop(
  files: readonly DroppedFile[],
  context: { sharedFolders: readonly string[]; folder: string | null },
): DropPlan {
  const attach: DropAttachment[] = [];
  for (const dropped of files.slice(0, MAX_DROPPED_ITEMS)) {
    const { file, path, name } = dropped;
    if (file !== null && imageExtension(file.type) !== null) {
      attach.push({ name, file });
      continue;
    }
    if (path === null || path === '') {
      if (file !== null) attach.push({ name, file });
      continue;
    }
    const isShared = context.sharedFolders.some((shared) => isWithin(path, shared));
    const linux = isShared ? guestFolder(path) : null;
    const typed = linux === null ? null : mentionPath(linux, context.folder);
    const mention = typed !== null && isMentionSafe(typed) ? typed : null;
    attach.push({ name, path, mention, isUnsafeName: typed !== null && mention === null });
  }
  return { attach, isCut: files.length > MAX_DROPPED_ITEMS };
}
