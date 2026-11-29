// What the folder picker asks the shell (`desktop_picker_*` in src-tauri/src/desktop/picker) and
// what it answers; see 〈選資料夾〉 in docs/claude-desktop.md. Answers are checked here before the
// picker shows them: Linux's folder names come through the shell.

export type Sharing = 'shared' | 'none';

export type PlaceKind = 'home' | 'desktop' | 'documents' | 'downloads' | 'volume';

/** One of this computer's usual places; `name` is the folder's own name. */
export interface Place {
  kind: PlaceKind;
  name: string;
  path: string;
}

/** One of the account's shared folders. */
export interface SharedPlace {
  name: string;
  path: string;
  readOnly: boolean;
  available: boolean;
}

export interface Places {
  /** The account's name, as the person knows it. */
  account: string;
  /** A folder of this computer to open first, else null. */
  start: string | null;
  computer: Place[];
  shared: SharedPlace[];
  linuxHome: string;
}

export interface HostEntry {
  name: string;
  path: string;
  sharing: Sharing;
  hidden: boolean;
}

/** The folders inside a folder of this computer. */
export interface HostListing {
  path: string;
  /** Null at a disk's root. */
  parent: string | null;
  sharing: Sharing;
  entries: HostEntry[];
  truncated: boolean;
}

/** The folders inside a Linux folder, by name. */
export interface LinuxListing {
  path: string;
  parent: string | null;
  entries: string[];
  truncated: boolean;
}

export type PickerAnswer =
  | { kind: 'cancel' }
  | { kind: 'host'; paths: string[]; share: boolean; replace?: boolean }
  | { kind: 'linux'; paths: string[] };

/** The shell's side of an open picker; every call names the request it is for. */
export interface PickerHost {
  places(request: number): Promise<Places>;
  list(request: number, path: string): Promise<HostListing>;
  linuxList(request: number, path: string): Promise<LinuxListing>;
  /** Makes `name` inside `parent`; resolves to the new folder's path. */
  makeFolder(request: number, parent: string, name: string): Promise<string>;
  /** The system's own folder dialog: the chosen folder, or null when the person cancelled. */
  browse(request: number): Promise<string | null>;
  answer(request: number, answer: PickerAnswer): Promise<void>;
}

/** As `cm-desktop-wire` and the shell allow. */
export const PICKER_LIMITS = {
  entries: 4096,
  chosen: 32,
  places: 512,
  /** A path in UTF-16 units: Windows' long paths. */
  path: 32_768,
  name: 1024,
} as const;

type Fields = Record<string, unknown>;

function isRecord(value: unknown): value is Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

// biome-ignore lint/suspicious/noControlCharactersInRegex: a path or name never holds them
const CONTROL = /[\u0000-\u001f\u007f]/;

function isPath(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    value.length <= PICKER_LIMITS.path &&
    !CONTROL.test(value)
  );
}

function isName(value: unknown): value is string {
  return (
    typeof value === 'string' &&
    value.length > 0 &&
    value.length <= PICKER_LIMITS.name &&
    !CONTROL.test(value)
  );
}

const isSharing = (value: unknown): value is Sharing => value === 'shared' || value === 'none';
const PLACE_KINDS: ReadonlySet<unknown> = new Set([
  'home',
  'desktop',
  'documents',
  'downloads',
  'volume',
]);

function isParent(value: unknown): value is string | null | undefined {
  return value === null || value === undefined || isPath(value);
}

/** A list of at most `max` items, each parsed, or null when it is not one. */
function listOf<T>(value: unknown, max: number, parse: (item: unknown) => T | null): T[] | null {
  if (!Array.isArray(value) || value.length > max) return null;
  const items: T[] = [];
  for (const item of value as unknown[]) {
    const parsed = parse(item);
    if (parsed === null) return null;
    items.push(parsed);
  }
  return items;
}

function parsePlace(value: unknown): Place | null {
  if (!isRecord(value)) return null;
  const { kind, name, path } = value;
  if (!PLACE_KINDS.has(kind) || !isName(name) || !isPath(path)) return null;
  return { kind: kind as PlaceKind, name, path };
}

function parseSharedPlace(value: unknown): SharedPlace | null {
  if (!isRecord(value)) return null;
  const { name, path, readOnly, available } = value;
  if (!isName(name) || !isPath(path)) return null;
  if (typeof readOnly !== 'boolean' || typeof available !== 'boolean') return null;
  return { name, path, readOnly, available };
}

export function parsePlaces(value: unknown): Places | null {
  if (!isRecord(value)) return null;
  const { account, start = null, linuxHome } = value;
  if (typeof account !== 'string' || account.length > PICKER_LIMITS.name) return null;
  if (start !== null && !isPath(start)) return null;
  if (!isLinuxPath(linuxHome)) return null;
  const computer = listOf(value.computer, PICKER_LIMITS.places, parsePlace);
  const shared = listOf(value.shared, PICKER_LIMITS.places, parseSharedPlace);
  if (!computer || !shared) return null;
  return { account, start, computer, shared, linuxHome };
}

function parseHostEntry(value: unknown): HostEntry | null {
  if (!isRecord(value)) return null;
  const { name, path, sharing, hidden } = value;
  if (!isName(name) || !isPath(path) || !isSharing(sharing) || typeof hidden !== 'boolean') {
    return null;
  }
  return { name, path, sharing, hidden };
}

export function parseHostListing(value: unknown): HostListing | null {
  if (!isRecord(value)) return null;
  const { path, parent, sharing, truncated } = value;
  if (!isPath(path) || !isParent(parent) || !isSharing(sharing)) return null;
  if (typeof truncated !== 'boolean') return null;
  const entries = listOf(value.entries, PICKER_LIMITS.entries, parseHostEntry);
  if (!entries) return null;
  return { path, parent: parent ?? null, sharing, entries, truncated };
}

/** An absolute Linux path without empty, `.` or `..` segments, as the wire allows. */
export function isLinuxPath(value: unknown): value is string {
  if (!isPath(value) || !value.startsWith('/')) return false;
  if (value === '/') return true;
  return value
    .slice(1)
    .split('/')
    .every((segment) => segment !== '' && segment !== '.' && segment !== '..');
}

/** A Linux folder name that joins onto its folder's path as one segment. */
export function isLinuxName(value: unknown): value is string {
  return isName(value) && value !== '.' && value !== '..' && !value.includes('/');
}

/** Names Linux could not have given are left out rather than refusing the whole folder. */
export function parseLinuxListing(value: unknown): LinuxListing | null {
  if (!isRecord(value)) return null;
  const { path, parent, entries, truncated } = value;
  if (!isLinuxPath(path) || typeof truncated !== 'boolean') return null;
  if (!(parent === null || parent === undefined || isLinuxPath(parent))) return null;
  if (!Array.isArray(entries) || entries.length > PICKER_LIMITS.entries) return null;
  return {
    path,
    parent: parent ?? null,
    entries: (entries as unknown[]).filter(isLinuxName),
    truncated,
  };
}

export function parseMadeFolder(value: unknown): string | null {
  return isRecord(value) && isPath(value.path) ? value.path : null;
}

export function parseBrowsed(value: unknown): string | null | undefined {
  if (value === null) return null;
  return isPath(value) ? value : undefined;
}
