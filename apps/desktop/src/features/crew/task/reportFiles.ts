// What a file named in a report points at, so that it opens somewhere the person can see it,
// and the folders it may be opened from: a member's words never reach further than those.
import { hostPath } from '@/features/claudeChat/fileLinks';
import type { TeamChangedFile } from '@/ipc/types';
import { isWithin } from '@/lib/paths';

export interface ReportFile {
  /** Within the repository when `changed`, else on this computer. */
  path: string;
  /** One of the files the task changed: it opens in the 改動 view. */
  changed: boolean;
}

const ABSOLUTE = /^(\/|[A-Za-z]:[\\/])/;
/** Where members put what they deliver: in the repository, never in a task's worktree. */
const DELIVERABLES = '.claude/crew-files/';
const LINE = /(?::(\d+))?(?::\d+)?$/;
/** The repository around a task's worktree. */
const AROUND_WORKTREE = /^(.*?)[\\/]\.claude[\\/]worktrees[\\/]/;

const bare = (path: string) => path.replace(/^(\.\/)+/, '');

/** `path` as the app takes one: no `.`, no doubled slash, and none at the end of a folder's. */
function plain(path: string): string {
  const parts = path.split('/').filter((part) => part !== '' && part !== '.');
  return `${path.startsWith('/') ? '/' : ''}${parts.join('/')}`;
}

/** `inside` from `folder`, or null where it cannot be placed. */
function placed(inside: string, folder: string | undefined): string | null {
  if (!folder || inside.startsWith('~') || inside.split('/').includes('..')) return null;
  if (inside === '') return folder;
  return folder.includes('\\')
    ? `${folder}\\${inside.replaceAll('/', '\\')}`
    : `${folder}/${inside}`;
}

/**
 * A changed file, else a path on this computer: relative ones from `base` (the task's own
 * worktree or its folder), and delivered ones from the `repository`. Null when it cannot be
 * placed.
 */
export function resolveFile(
  path: string,
  changed: readonly TeamChangedFile[],
  base: string | undefined,
  repository: string | undefined = base,
): ReportFile | null {
  const named = plain(path);
  const inside = base && named.startsWith(`${base}/`) ? named.slice(base.length + 1) : named;
  if (changed.some((file) => file.path === inside)) return { path: inside, changed: true };
  if (ABSOLUTE.test(named)) return { path: named, changed: false };
  const found = placed(inside, inside.startsWith(DELIVERABLES) ? repository : base);
  return found === null ? null : { path: found, changed: false };
}

/**
 * A delivered file as it was named: `path` or `path:line`, a relative one from the repository.
 */
export function deliveredFile(
  named: string,
  repository: string | undefined,
): { path: string; line?: number } | null {
  const suffix = LINE.exec(named);
  const written = named.slice(0, suffix?.index);
  const path = ABSOLUTE.test(written) ? written : placed(bare(written), repository);
  if (path === null) return null;
  return suffix?.[1] ? { path, line: Number(suffix[1]) } : { path };
}

/**
 * The folders a task's files may be opened from: the project's, the goal's own, the task's
 * worktree, and what was delivered to the repository around that worktree.
 */
export function reportRoots(
  folders: readonly string[],
  repository: string | undefined,
  worktree: string | undefined,
): string[] {
  const around = worktree ? AROUND_WORKTREE.exec(worktree)?.[1] : undefined;
  const delivered = placed(DELIVERABLES.slice(0, -1), around);
  return [...folders, repository, worktree, delivered].filter((root): root is string =>
    Boolean(root),
  );
}

/**
 * `path` as this computer names it when it is inside one of `roots`, else null; a path that
 * climbs with `..` is inside none. Links are the app's to follow, against the same folders.
 */
export function pathInProject(path: string, roots: readonly string[]): string | null {
  const local = hostPath(path, roots[0] ?? '');
  return roots.some((root) => isWithin(local, root)) ? local : null;
}
