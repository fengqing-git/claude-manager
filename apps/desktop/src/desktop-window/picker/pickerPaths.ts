import { baseName, isWithin, plainPath } from '@/lib/paths';

// Paths as the picker walks them. This computer's paths are macOS (`/Users/ann`) or Windows
// (`C:\Users\ann`, `\\server\share\folder`); Linux's are always POSIX.

const DRIVE_ROOT = /^[A-Za-z]:[\\/]/;
const SHARE_ROOT = /^[\\/]{2}[^\\/]+[\\/][^\\/]+/;

function isWindowsPath(path: string): boolean {
  return DRIVE_ROOT.test(path) || SHARE_ROOT.test(path);
}

/** The same folder, however the two spellings differ (Windows ignores case). */
export function isSamePath(a: string, b: string): boolean {
  return isWithin(a, b) && isWithin(b, a);
}

/** `path` and every folder above it, the disk's root first. */
export function hostAncestors(spelled: string): string[] {
  if (!isWindowsPath(spelled) && !spelled.startsWith('\\\\?\\')) return posixAncestors(spelled);
  const path = plainPath(spelled);
  const share = SHARE_ROOT.exec(path);
  const root = share ? share[0] : path.slice(0, 3);
  const separator = share ? '\\' : root.slice(2);
  const ancestors = [share ? root : `${root.slice(0, 2)}${separator}`];
  let current = share ? root : root.slice(0, 2);
  for (const segment of path.slice(root.length).split(/[\\/]/)) {
    if (!segment) continue;
    current = `${current}${separator}${segment}`;
    ancestors.push(current);
  }
  return ancestors;
}

export function linuxAncestors(path: string): string[] {
  return posixAncestors(path);
}

function posixAncestors(path: string): string[] {
  const ancestors = ['/'];
  let current = '';
  for (const segment of path.split('/')) {
    if (!segment) continue;
    current = `${current}/${segment}`;
    ancestors.push(current);
  }
  return ancestors;
}

/** A Linux folder inside `folder`. */
export function joinLinux(folder: string, name: string): string {
  return folder === '/' ? `/${name}` : `${folder}/${name}`;
}

/** The folder's own name; a drive's root is its letter, as Windows says it (`C:`). */
export function folderName(path: string): string {
  if (/^[A-Za-z]:[\\/]?$/.test(path)) return path.slice(0, 2).toUpperCase();
  const share = SHARE_ROOT.exec(path);
  if (share && share[0].length >= path.replace(/[\\/]+$/, '').length) {
    return share[0].split(/[\\/]/).filter(Boolean).at(-1) ?? path;
  }
  return baseName(path);
}
