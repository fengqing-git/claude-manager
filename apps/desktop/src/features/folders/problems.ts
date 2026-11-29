import type { FolderView, OsError } from '@/ipc/types';

/**
 * What is wrong with a shared folder, as people tell it apart: macOS refusing the background
 * service (`refused`, EPERM), the folder's own permissions (`noPermission`, EACCES), a disk
 * that is not connected, or nothing more known (`inaccessible`).
 */
export type FolderProblemKind =
  | 'missing'
  | 'diskMissing'
  | 'changed'
  | 'refused'
  | 'noPermission'
  | 'inaccessible';

export interface FolderProblemInfo {
  kind: FolderProblemKind;
  /** While the daemon keeps finding the folder so: since when. It clears by itself. */
  since?: string;
  /** For 「詳細資訊」. */
  osError?: OsError;
  /** The disk's name, for `diskMissing`. */
  disk?: string;
}

/** The problems that can go away without sharing the folder again. */
const CAN_COME_BACK: ReadonlySet<FolderProblemKind> = new Set([
  'diskMissing',
  'refused',
  'noPermission',
  'inaccessible',
]);

/** `/Volumes/Backup/app` → `Backup`. */
export function diskName(path: string): string | undefined {
  const [, volumes, disk] = path.split('/');
  return volumes === 'Volumes' && disk ? disk : undefined;
}

/** `null` for a folder that is fine. Windows has one text for every folder it can't open. */
export function folderProblem(folder: FolderView, isWindows: boolean): FolderProblemInfo | null {
  const issue = folder.issue;
  const kind = problemKind(folder, isWindows);
  if (!kind) return null;
  const disk = kind === 'diskMissing' ? diskName(folder.path) : undefined;
  const since = CAN_COME_BACK.has(kind) ? issue?.unreachableSince : undefined;
  return {
    kind,
    ...(since ? { since } : {}),
    ...(issue?.osError ? { osError: issue.osError } : {}),
    ...(disk ? { disk } : {}),
  };
}

function problemKind(folder: FolderView, isWindows: boolean): FolderProblemKind | null {
  const cause = folder.issue?.cause;
  switch (folder.state) {
    case 'ok':
      return null;
    case 'changed':
      return 'changed';
    case 'missing':
      return cause === 'diskMissing' && diskName(folder.path) ? 'diskMissing' : 'missing';
    case 'inaccessible':
      if (isWindows) return 'inaccessible';
      if (cause === 'refused') return 'refused';
      if (cause === 'noPermission') return 'noPermission';
      return 'inaccessible';
  }
}
