// `/Users/Shared` is everyone's folder, nobody's home.
const HOME_PREFIX = /^\/Users\/(?!Shared(?:\/|$))[^/]+(?=\/|$)/;
const WINDOWS_VERBATIM_PREFIX = /^\\\\\?\\(?=[A-Za-z]:\\)/;
const WINDOWS_VERBATIM_DRIVE = /^\\\\\?\\(?=[A-Za-z]:[\\/])/;
const WINDOWS_VERBATIM_SHARE = /^\\\\\?\\UNC\\/i;

/** A Windows path such as `C:\Users\me` or `\\?\C:\Users\me`; Linux and macOS paths are POSIX. */
function isWindowsPath(path: string): boolean {
  return /^(?:[A-Za-z]:[\\/]|\\\\)/.test(path);
}

/** `C:\` for a Windows drive path, else nothing: the part that is never trimmed. */
function windowsRoot(path: string): string {
  return /^(?:\\\\\?\\)?[A-Za-z]:\\/.exec(path)?.[0] ?? '';
}

function lastSeparator(path: string): number {
  return isWindowsPath(path)
    ? Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/'))
    : path.lastIndexOf('/');
}

function trimSeparators(path: string): string {
  if (!isWindowsPath(path)) return path.replace(/\/+$/, '');
  const root = windowsRoot(path);
  const trimmed = path.replace(/[\\/]+$/, '');
  return trimmed.length < root.length ? root : trimmed;
}

/** The last path component, such as `app` for `/Users/me/Developer/app` or `C:\Dev\app`. */
export function baseName(path: string): string {
  const trimmed = trimSeparators(path);
  if (isWindowsPath(trimmed) && trimmed === windowsRoot(trimmed)) return trimmed;
  const index = lastSeparator(trimmed);
  return index === -1 ? trimmed : trimmed.slice(index + 1) || '/';
}

/** For showing a path: the home folder as `~`, the way Terminal does, and no Windows `\\\\?\\` prefix. */
export function tildePath(path: string): string {
  return path.replace(WINDOWS_VERBATIM_PREFIX, '').replace(HOME_PREFIX, '~');
}

export function parentPath(path: string): string {
  const trimmed = trimSeparators(path);
  if (isWindowsPath(trimmed)) {
    const root = windowsRoot(trimmed);
    const index = lastSeparator(trimmed);
    return index < root.length ? root || trimmed : trimmed.slice(0, index);
  }
  const index = trimmed.lastIndexOf('/');
  return index <= 0 ? '/' : trimmed.slice(0, index);
}

/**
 * A Windows path without the `\\?\` prefix of a canonical one: `\\?\C:\a` is `C:\a`, and
 * `\\?\UNC\server\share` is `\\server\share`. Any other path as it is.
 */
export function plainPath(path: string): string {
  const share = WINDOWS_VERBATIM_SHARE.exec(path);
  if (share) return `\\\\${path.slice(share[0].length)}`;
  return path.replace(WINDOWS_VERBATIM_DRIVE, '');
}

/** A Windows path as its spellings compare: plain, one `\` between parts, in lower case. */
function windowsKey(path: string): string {
  const plain = plainPath(path);
  const isShare = /^[\\/]{2}/.test(plain);
  const parts = plain.slice(isShare ? 2 : 0).replace(/[\\/]+/g, '\\');
  const key = `${isShare ? '\\\\' : ''}${parts}`.toLowerCase();
  // A drive's own root keeps its separator: `c:\` is not `c:`.
  return /^[a-z]:\\$/.test(key) ? key : key.replace(/\\+$/, '');
}

/**
 * Whether `path` is `folder` itself or inside it. Windows paths ignore letter case, the kind of
 * separator, and the `\\?\` prefix the daemon's canonical paths carry and dropped files lack. A
 * path that climbs with `..` is never inside: its spelling says nothing of where it ends.
 */
export function isWithin(path: string, folder: string): boolean {
  if (isWindowsPath(folder)) {
    if (!isWindowsPath(path) || path.split(/[\\/]/).includes('..')) return false;
    const base = windowsKey(folder);
    const candidate = windowsKey(path);
    return candidate === base || candidate.startsWith(base.endsWith('\\') ? base : `${base}\\`);
  }
  if (path.split('/').includes('..')) return false;
  const base = folder.replace(/\/+$/, '');
  return path === base || path.startsWith(`${base}/`);
}
