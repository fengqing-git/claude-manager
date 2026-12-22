import { baseName, parentPath, plainPath } from './paths';

const WINDOWS_DRIVE = /^([A-Za-z]:)(?=[\\/]|$)/;
const MAC_VOLUME = /^\/Volumes\/([^/]+)/;

/** The disk a path is on, as people call it: `D:` or `T7`. Null on a Mac's own disk. */
export function diskOf(path: string): string | null {
  const plain = plainPath(path);
  return WINDOWS_DRIVE.exec(plain)?.[1]?.toUpperCase() ?? MAC_VOLUME.exec(plain)?.[1] ?? null;
}

/** Whether two places share a Mac's disk, so that a sandbox moves between them without a copy. */
export function shareMacDisk(a: string, b: string): boolean {
  return diskOf(a) === diskOf(b) && !WINDOWS_DRIVE.test(plainPath(a));
}

/**
 * A place in a word: the disk it is on, or, on the Mac's own disk, the folder it was made in.
 * `path` is the place itself, such as `/Volumes/T7/Claude Manager Linux`.
 */
export function placeName(path: string): string {
  return diskOf(path) ?? baseName(parentPath(path));
}
