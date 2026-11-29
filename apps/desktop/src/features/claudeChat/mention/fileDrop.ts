// What a drop of files onto the window becomes: photos to attach, `@` mentions to insert, and
// what could not be added, with the reason for the first. Pure; the composer acts on the plan.
import type { DroppedFile } from '@/ipc/client';
import { isWithin } from '@/lib/paths';
import { imageExtension } from '../composerFiles';
import { guestFolder } from '../fileLinks';
import { isMentionSafe } from './mentions';

export type DropRefusal = 'notShared' | 'imageNotShared' | 'unsafeName' | 'noPath';

export interface DropPlan {
  images: readonly File[];
  /** Paths to follow `@`: relative to the session's folder when inside it, else absolute. */
  mentions: readonly string[];
  refused: readonly { name: string; reason: DropRefusal }[];
  /** More than `MAX_DROPPED_ITEMS` came: only the first were planned. */
  isCut: boolean;
}

export const MAX_DROPPED_ITEMS = 20;

const IMAGE_NAME = /\.(?:png|jpe?g|gif|webp)$/i;

/** Where the dropped path sits for the session: relative inside its folder, else absolute. */
function mentionPath(linux: string, folder: string | null): string {
  if (folder === null || folder === '/') return linux;
  const base = folder.replace(/\/+$/, '');
  return linux.startsWith(`${base}/`) ? linux.slice(base.length + 1) : linux;
}

/**
 * 1.1's five rules, the first that fits, for the first 20 items. `sharedFolders`: this computer's
 * paths of the folders shared with this account that are in working order; `folder`: the
 * session's folder in Linux.
 */
export function planDrop(
  files: readonly DroppedFile[],
  context: { sharedFolders: readonly string[]; folder: string | null },
): DropPlan {
  const images: File[] = [];
  const mentions: string[] = [];
  const refused: { name: string; reason: DropRefusal }[] = [];
  for (const dropped of files.slice(0, MAX_DROPPED_ITEMS)) {
    const { file, path, name } = dropped;
    if (file !== null && imageExtension(file.type) !== null) {
      images.push(file);
      continue;
    }
    if (path === null || path === '') {
      refused.push({ name, reason: 'noPath' });
      continue;
    }
    const linux = guestFolder(path);
    const isShared = context.sharedFolders.some((shared) => isWithin(path, shared));
    if (!isShared || linux === null) {
      refused.push({ name, reason: IMAGE_NAME.test(name) ? 'imageNotShared' : 'notShared' });
      continue;
    }
    const mention = mentionPath(linux, context.folder);
    if (!isMentionSafe(mention)) {
      refused.push({ name, reason: 'unsafeName' });
      continue;
    }
    mentions.push(mention);
  }
  return { images, mentions, refused, isCut: files.length > MAX_DROPPED_ITEMS };
}
