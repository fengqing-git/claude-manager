// What a finished tool call gave back, as the plugin read it from the CLI's typed result
// (`tool_end.detail`). The plugin already cuts everything to these bounds; anything that still
// passes one, or has another shape, is not shown at all. Nothing in it is ever run or opened here.
import { isRecord } from './wireValues';

const MAX_STDOUT_CHARS = 65_536;
const MAX_STDERR_CHARS = 16_384;
const MAX_NOTE_CHARS = 300;
const MAX_PATH_CHARS = 4096;
const MAX_HUNKS = 40;
const MAX_PATCH_LINES = 2000;
const MAX_LINE_CHARS = 1000;
const MAX_PATCH_CHARS = 200_000;
const MAX_SOURCES = 20;
const MAX_TITLE_CHARS = 300;
const MAX_QUERY_CHARS = 2000;
const MAX_URL_CHARS = 2048;
const MAX_IMAGE_DATA_CHARS = 524_288;
const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp'] as const;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;
const CONTROL = /\p{Cc}/u;

export interface PatchHunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  lines: readonly string[];
}

export type ToolDetail =
  | {
      kind: 'bash';
      stdout: string;
      stderr: string;
      isInterrupted: boolean;
      note: string;
      cutChars: number;
    }
  | {
      kind: 'patch';
      path: string;
      hunks: readonly PatchHunk[];
      isNewFile: boolean;
      cutLines: number;
    }
  | { kind: 'sources'; query: string; sources: readonly { title: string; url: string }[] }
  | { kind: 'fetch'; url: string; code: number | null; bytes: number | null }
  | {
      kind: 'image';
      mediaType: (typeof IMAGE_TYPES)[number];
      data: string | null;
      bytes: number | null;
    };

/** A string of at most `limit` characters, or null. */
function bounded(value: unknown, limit: number): string | null {
  return typeof value === 'string' && value.length <= limit ? value : null;
}

function count(value: unknown): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

/** A number the wire may leave out: null stays null, anything but a count is a bad shape. */
function optionalCount(value: unknown): number | null | undefined {
  if (value === null || value === undefined) return null;
  return count(value) ?? undefined;
}

/** Only an http(s) address is ever offered to open. */
export function webUrl(value: unknown): string | null {
  const url = bounded(value, MAX_URL_CHARS);
  return url !== null && /^https?:\/\/\S+$/i.test(url) && !CONTROL.test(url) ? url : null;
}

function parseBash(raw: Record<string, unknown>): ToolDetail | null {
  const stdout = bounded(raw.stdout, MAX_STDOUT_CHARS);
  const stderr = bounded(raw.stderr, MAX_STDERR_CHARS);
  const note = raw.note === undefined ? '' : bounded(raw.note, MAX_NOTE_CHARS);
  const cutChars = count(raw.cut ?? 0);
  if (stdout === null || stderr === null || note === null || cutChars === null) return null;
  if (typeof raw.interrupted !== 'boolean') return null;
  return { kind: 'bash', stdout, stderr, isInterrupted: raw.interrupted, note, cutChars };
}

function parseHunk(raw: unknown): PatchHunk | null {
  if (!isRecord(raw) || !Array.isArray(raw.lines)) return null;
  const oldStart = count(raw.oldStart);
  const oldLines = count(raw.oldLines);
  const newStart = count(raw.newStart);
  const newLines = count(raw.newLines);
  if (oldStart === null || oldLines === null || newStart === null || newLines === null) return null;
  const lines: string[] = [];
  for (const line of raw.lines) {
    const checked = bounded(line, MAX_LINE_CHARS);
    if (checked === null) return null;
    lines.push(checked);
  }
  return { oldStart, oldLines, newStart, newLines, lines };
}

function parsePatch(raw: Record<string, unknown>): ToolDetail | null {
  const path = bounded(raw.path, MAX_PATH_CHARS);
  const cutLines = count(raw.cut ?? 0);
  const created = raw.created ?? false;
  if (path === null || path === '' || cutLines === null || typeof created !== 'boolean') {
    return null;
  }
  if (!Array.isArray(raw.hunks) || raw.hunks.length > MAX_HUNKS) return null;
  const hunks: PatchHunk[] = [];
  let lines = 0;
  let chars = 0;
  for (const item of raw.hunks) {
    const hunk = parseHunk(item);
    if (hunk === null) return null;
    lines += hunk.lines.length;
    for (const line of hunk.lines) chars += line.length;
    if (lines > MAX_PATCH_LINES || chars > MAX_PATCH_CHARS) return null;
    hunks.push(hunk);
  }
  return { kind: 'patch', path, hunks, isNewFile: created, cutLines };
}

function parseSources(raw: Record<string, unknown>): ToolDetail | null {
  const query = raw.query === undefined ? '' : bounded(raw.query, MAX_QUERY_CHARS);
  if (query === null || !Array.isArray(raw.sources) || raw.sources.length > MAX_SOURCES) {
    return null;
  }
  const sources: { title: string; url: string }[] = [];
  for (const item of raw.sources) {
    if (!isRecord(item)) return null;
    const title = bounded(item.title, MAX_TITLE_CHARS);
    const url = webUrl(item.url);
    if (title === null || url === null) return null;
    sources.push({ title, url });
  }
  return { kind: 'sources', query, sources };
}

function parseFetch(raw: Record<string, unknown>): ToolDetail | null {
  const url = webUrl(raw.url);
  const code = optionalCount(raw.code);
  const bytes = optionalCount(raw.bytes);
  return url === null || code === undefined || bytes === undefined
    ? null
    : { kind: 'fetch', url, code, bytes };
}

function parseImage(raw: Record<string, unknown>): ToolDetail | null {
  const mediaType = IMAGE_TYPES.find((type) => type === raw.mediaType);
  const bytes = optionalCount(raw.bytes);
  if (mediaType === undefined || bytes === undefined) return null;
  if (raw.data === null || raw.data === undefined) {
    return { kind: 'image', mediaType, data: null, bytes };
  }
  const data = bounded(raw.data, MAX_IMAGE_DATA_CHARS);
  if (data === null || !BASE64.test(data)) return null;
  return { kind: 'image', mediaType, data, bytes };
}

/** `tool_end.detail` from the wire; null for anything not exactly as agreed. */
export function parseToolDetail(raw: unknown): ToolDetail | null {
  if (!isRecord(raw)) return null;
  switch (raw.kind) {
    case 'bash':
      return parseBash(raw);
    case 'patch':
      return parsePatch(raw);
    case 'sources':
      return parseSources(raw);
    case 'fetch':
      return parseFetch(raw);
    case 'image':
      return parseImage(raw);
    default:
      return null;
  }
}
