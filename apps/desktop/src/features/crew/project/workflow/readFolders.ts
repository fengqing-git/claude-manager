// What may go on a project's list of folders members read without asking. The daemon checks
// again, and keeps each folder where it really is once links are followed; this says what it
// can while the person types.
import type { ApiError } from '@/ipc/types';
import { charLength, MAX_READ_FOLDER_CHARS, MAX_READ_FOLDERS } from '../../lineup/model/limits';

export type FolderProblem =
  | 'full'
  | 'tooLong'
  | 'relative'
  | 'parent'
  | 'taken'
  | 'missing'
  | 'outside';

/** From the top of a disk: `/…`, `C:\…` or a Windows share. */
const ABSOLUTE = /^(?:\/|[A-Za-z]:[\\/]|\\\\)/;

/** Without the separators it may end in, as the daemon keeps it. */
function bare(folder: string): string {
  return folder.replace(/(.)[\\/]+$/, '$1');
}

export function isSameFolder(one: string, other: string): boolean {
  return bare(one) === bare(other);
}

export function folderProblem(folder: string, folders: readonly string[]): FolderProblem | null {
  if (!folder) return null;
  if (folders.length >= MAX_READ_FOLDERS) return 'full';
  if (charLength(folder) > MAX_READ_FOLDER_CHARS) return 'tooLong';
  if (!ABSOLUTE.test(folder)) return 'relative';
  if (folder.split(/[\\/]/).includes('..')) return 'parent';
  return folders.some((each) => isSameFolder(each, folder)) ? 'taken' : null;
}

/** The daemon's `reason`s for a folder it would not keep. */
const REASONS = new Map<string, FolderProblem>([
  ['too_many', 'full'],
  ['too_long', 'tooLong'],
  ['relative', 'relative'],
  ['parent', 'parent'],
  ['missing', 'missing'],
  ['outside', 'outside'],
]);

export interface RefusedFolder {
  problem: FolderProblem;
  /** The folder it named, as given or as it really is. */
  folder: string | undefined;
}

/** Why the daemon would not keep the list, where it is a folder the sheet has words for. */
export function refusedFolder(error: ApiError): RefusedFolder | null {
  const { field, reason, folder } = error.params ?? {};
  if (error.code !== 'invalid_request' || field !== 'memberReadFolders' || !reason) return null;
  const problem = REASONS.get(reason);
  return problem ? { problem, folder } : null;
}

/** A folder inside the project's main one, for the field to show how a path is written. */
export function exampleFolder(main: string | undefined): string | null {
  if (!main) return null;
  const separator = /^(?:[A-Za-z]:|\\\\)/.test(main) ? '\\' : '/';
  const base = bare(main);
  return `${base}${base.endsWith(separator) ? '' : separator}docs`;
}
