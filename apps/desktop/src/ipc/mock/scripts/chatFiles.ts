// The bridge's answer to `list_files` in the mock: the same small tree in every folder, ranked
// the way guest/claude-gui/files.py ranks a folder's files for the view's `@` list.
import type { MockChatSwitches } from '../chatSwitches';
import { isRequestId } from './wireChecks';

/** The tree every folder holds; one path has spaces, which the view leaves out of its list. */
export const MOCK_FILES: readonly string[] = [
  'README.md',
  'package.json',
  'src/auth.rs',
  'src/session.rs',
  'src/client.rs',
  'src/auth/token.rs',
  'tests/auth_test.rs',
  'docs/setup.md',
  'My Notes/todo list.md',
];

/** How long the bridge takes to list a folder. */
const ANSWER_MS = 80;
const MAX_QUERY_CHARS = 200;
const MAX_ROOT_CHARS = 4096;
const DEFAULT_LIMIT = 12;
const MAX_LIMIT = 50;

export interface MockFileEntry {
  path: string;
  isDir: boolean;
}

export interface FileListCommand {
  type: string;
  requestId?: unknown;
  query?: unknown;
  root?: unknown;
  limit?: unknown;
}

/** Every file, and every folder above one with a trailing `/`. */
function entriesOf(files: readonly string[]): MockFileEntry[] {
  const folders = new Set<string>();
  for (const file of files) {
    const parts = file.split('/');
    for (let depth = 1; depth < parts.length; depth += 1) {
      folders.add(`${parts.slice(0, depth).join('/')}/`);
    }
  }
  return [
    ...files.map((path) => ({ path, isDir: false })),
    ...[...folders].map((path) => ({ path, isDir: true })),
  ];
}

const ENTRIES = entriesOf(MOCK_FILES);

const segmentsOf = (path: string) => path.replace(/\/$/, '').split('/');

function isInOrder(query: string, path: string): boolean {
  let at = 0;
  for (const character of path) {
    if (character === query[at]) at += 1;
    if (at === query.length) return true;
  }
  return false;
}

/** How well `path` fits the lower-cased query: 0 best, null for no match. */
export function rankOf(path: string, query: string): number | null {
  if (query === '') return 0;
  const lower = path.toLowerCase();
  const name = segmentsOf(lower).at(-1) ?? '';
  if (lower.startsWith(query)) return 0;
  if (name.startsWith(query)) return 1;
  if (name.includes(query)) return 2;
  if (lower.includes(query)) return 3;
  return isInOrder(query, lower) ? 4 : null;
}

/** The best `limit` entries for `query`: by rank, then depth, then length, then the path. */
export function rankFiles(
  query: string,
  limit: number,
  entries: readonly MockFileEntry[] = ENTRIES,
): MockFileEntry[] {
  const lowered = query.toLowerCase();
  return entries
    .flatMap((entry) => {
      const rank = rankOf(entry.path, lowered);
      return rank === null ? [] : [{ entry, rank }];
    })
    .sort(
      (a, b) =>
        a.rank - b.rank ||
        segmentsOf(a.entry.path).length - segmentsOf(b.entry.path).length ||
        a.entry.path.length - b.entry.path.length ||
        (a.entry.path < b.entry.path ? -1 : a.entry.path > b.entry.path ? 1 : 0),
    )
    .slice(0, limit)
    .map(({ entry }) => entry);
}

function isRoot(value: unknown): boolean {
  return (
    value === undefined ||
    (typeof value === 'string' && value.startsWith('/') && value.length <= MAX_ROOT_CHARS)
  );
}

function limitOf(value: unknown): number | null {
  if (value === undefined) return DEFAULT_LIMIT;
  return Number.isInteger(value) && (value as number) >= 1 && (value as number) <= MAX_LIMIT
    ? (value as number)
    : null;
}

export function createChatFiles(session: {
  send(message: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
  switches: MockChatSwitches;
}) {
  const { send, switches } = session;
  return {
    /** Answers `list_files`; false when `command` is something else. */
    answer(command: FileListCommand): boolean {
      if (command.type !== 'list_files') return false;
      const { requestId, query, root } = command;
      // Without an id there is nothing to answer to.
      if (!isRequestId(requestId)) return true;
      const limit = limitOf(command.limit);
      const entries =
        typeof query === 'string' && query.length <= MAX_QUERY_CHARS && isRoot(root) && limit
          ? rankFiles(query, limit)
          : null;
      session.schedule(ANSWER_MS, () => {
        if (entries === null || switches.takeFileListFailure()) {
          send({ type: 'files_failed', requestId });
          return;
        }
        send({ type: 'files', requestId, entries, isPartial: switches.takeFileListCut() });
      });
      return true;
    },
  };
}
