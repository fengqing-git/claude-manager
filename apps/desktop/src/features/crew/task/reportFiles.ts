// What a file named in a report points at, so that it opens somewhere the person can see it.
import type { TeamChangedFile } from '@/ipc/types';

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

const bare = (path: string) => path.replace(/^(\.\/)+/, '');

/** `inside` from `folder`, or null where it cannot be placed. */
function placed(inside: string, folder: string | undefined): string | null {
  if (!folder || inside.startsWith('~') || inside.split('/').includes('..')) return null;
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
  const inside = base && path.startsWith(`${base}/`) ? path.slice(base.length + 1) : bare(path);
  if (changed.some((file) => file.path === inside)) return { path: inside, changed: true };
  if (ABSOLUTE.test(path)) return { path, changed: false };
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
