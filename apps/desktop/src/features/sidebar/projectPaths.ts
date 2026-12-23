// Project folders as the sidebar groups conversations: one per folder, however its path is
// spelled, named after the folder with as much of the path before it as tells two apart.
import { baseName, plainPath } from '@/lib/paths';

const WINDOWS_PATH = /^(?:\\\\\?\\)?(?:[A-Za-z]:[\\/]|\\\\)/;

/** One key per folder: Windows paths compare plain, with `\`, in lower case. */
export function projectKey(path: string): string {
  if (!WINDOWS_PATH.test(path)) return path.length > 1 ? path.replace(/\/+$/, '') : path;
  const plain = plainPath(path).replace(/\//g, '\\');
  const key = plain.toLowerCase();
  return /^[a-z]:\\$/.test(key) ? key : key.replace(/\\+$/, '');
}

/** The folders of `path`, outermost first, without the drive or the leading `/`. */
function partsOf(path: string): string[] {
  const plain = plainPath(path);
  return plain.split(WINDOWS_PATH.test(plain) ? /[\\/]+/ : /\/+/).filter(Boolean);
}

export interface ProjectName {
  /** The folder's own name. */
  name: string;
  /** Folders before it that tell it apart from another of the same name, such as `Work`. */
  hint: string | null;
}

/** Its name and what tells it apart, in one line. */
export function wholeName({ name, hint }: ProjectName): string {
  return hint ? `${name} · ${hint}` : name;
}

/**
 * Each folder's name; folders that share one also get the shortest run of parent folders that
 * makes each different, as an editor's tabs do (`app — Work`, `app — Personal`).
 */
export function projectNames(paths: readonly string[]): Map<string, ProjectName> {
  const names = new Map<string, ProjectName>();
  const byName = new Map<string, string[]>();
  for (const path of paths) {
    const name = baseName(plainPath(path));
    const same = byName.get(name.toLocaleLowerCase()) ?? [];
    same.push(path);
    byName.set(name.toLocaleLowerCase(), same);
    names.set(path, { name, hint: null });
  }
  for (const same of byName.values()) {
    if (same.length < 2) continue;
    const parents = same.map((path) => partsOf(path).slice(0, -1).reverse());
    for (const [index, path] of same.entries()) {
      const own = parents[index] ?? [];
      let depth = 1;
      while (
        depth < own.length &&
        parents.some(
          (other, at) =>
            at !== index && other.slice(0, depth).join('/') === own.slice(0, depth).join('/'),
        )
      ) {
        depth += 1;
      }
      const hint = own.slice(0, depth).reverse().join('/');
      const known = names.get(path);
      if (known) names.set(path, { ...known, hint: hint || null });
    }
  }
  return names;
}
