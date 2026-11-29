// What a finished call's own record says beyond its text, for the view to draw: a command's
// output, a change's patch, a search's sources, a fetch, an image that was read. Built only from
// fields of the types the CLI gives them and cut to the wire's bounds; a record of any other shape
// gives none, and the view shows the call's text as before.
import { cutText } from './channel.ts';
import { pathOf } from './worktree.ts';

const MAX_STDOUT_CHARS = 65_536;
const MAX_STDERR_CHARS = 16_384;
const MAX_NOTE_CHARS = 300;
const MAX_HUNKS = 40;
const MAX_PATCH_LINES = 2000;
const MAX_LINE_CHARS = 1000;
const MAX_PATCH_CHARS = 200_000;
const MAX_SOURCES = 20;
const MAX_TITLE_CHARS = 300;
const MAX_QUERY_CHARS = 300;
const MAX_URL_CHARS = 2048;
const MAX_IMAGE_CHARS = 524_288;
const IMAGE_TYPES: ReadonlySet<unknown> = new Set([
  'image/png',
  'image/jpeg',
  'image/gif',
  'image/webp',
]);
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;
const CONTROL = /\p{Cc}/u;

type Fields = Record<string, unknown>;
type Hunk = { oldStart: number; oldLines: number; newStart: number; newLines: number };

function fieldsOf(value: unknown): Fields | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Fields)
    : null;
}

function isCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

/** A count the record may leave out (null); undefined when it holds something else. */
function countOrNull(value: unknown): number | null | undefined {
  if (value === undefined || value === null) return null;
  return isCount(value) ? value : undefined;
}

/** A web address as the view may open one; null for any other. */
function urlOf(value: unknown): string | null {
  if (typeof value !== 'string' || value.length > MAX_URL_CHARS || CONTROL.test(value)) return null;
  return value.startsWith('https://') || value.startsWith('http://') ? value : null;
}

function bashOf(record: Fields): Fields | undefined {
  const { stdout, stderr, interrupted, returnCodeInterpretation: note = '' } = record;
  if (
    typeof stdout !== 'string' ||
    typeof stderr !== 'string' ||
    typeof interrupted !== 'boolean' ||
    typeof note !== 'string'
  ) {
    return undefined;
  }
  // Image data, or a command that goes on in the background, is no output to show.
  if (record.isImage === true || record.backgroundTaskId !== undefined) return undefined;
  const shown = cutText(stdout, MAX_STDOUT_CHARS);
  return {
    kind: 'bash',
    stdout: shown,
    stderr: cutText(stderr, MAX_STDERR_CHARS),
    interrupted,
    note: cutText(note, MAX_NOTE_CHARS),
    cut: stdout.length - shown.length,
  };
}

function hunkOf(value: unknown): (Hunk & { lines: readonly string[] }) | null {
  const hunk = fieldsOf(value);
  if (
    !hunk ||
    !isCount(hunk.oldStart) ||
    !isCount(hunk.oldLines) ||
    !isCount(hunk.newStart) ||
    !isCount(hunk.newLines) ||
    !Array.isArray(hunk.lines) ||
    !hunk.lines.every((line) => typeof line === 'string')
  ) {
    return null;
  }
  return {
    oldStart: hunk.oldStart,
    oldLines: hunk.oldLines,
    newStart: hunk.newStart,
    newLines: hunk.newLines,
    lines: hunk.lines,
  };
}

/** The hunks as far as the bounds go, in order and without a gap; `cut` counts the lines left. */
function hunksOf(value: unknown): { hunks: Fields[]; cut: number } | undefined {
  if (!Array.isArray(value)) return undefined;
  const hunks: Fields[] = [];
  let lines = 0;
  let chars = 0;
  let cut = 0;
  let isFull = false;
  for (const [index, item] of value.entries()) {
    const hunk = hunkOf(item);
    if (hunk === null) return undefined;
    if (index >= MAX_HUNKS) isFull = true;
    const kept: string[] = [];
    for (const line of hunk.lines) {
      const text = cutText(line, MAX_LINE_CHARS);
      if (lines >= MAX_PATCH_LINES || chars + text.length > MAX_PATCH_CHARS) isFull = true;
      if (isFull) {
        cut += 1;
        continue;
      }
      kept.push(text);
      lines += 1;
      chars += text.length;
    }
    if (kept.length > 0) hunks.push({ ...hunk, lines: kept });
  }
  return { hunks, cut };
}

function patchOf(tool: 'Edit' | 'Write', record: Fields): Fields | undefined {
  const path = pathOf(record.filePath);
  // A change held for review left the file as it was.
  if (path === null || record.staged === true) return undefined;
  if (tool === 'Write' && record.type !== 'create' && record.type !== 'update') return undefined;
  const patch = hunksOf(record.structuredPatch);
  if (!patch) return undefined;
  return {
    kind: 'patch',
    path,
    created: tool === 'Write' && record.type === 'create',
    cut: patch.cut,
    hunks: patch.hunks,
  };
}

function sourcesOf(record: Fields): Fields | undefined {
  const { query, results } = record;
  if (typeof query !== 'string' || !Array.isArray(results)) return undefined;
  const sources: { title: string; url: string }[] = [];
  for (const entry of results) {
    // A search's own commentary, between its lists of hits.
    if (typeof entry === 'string') continue;
    const hits = fieldsOf(entry)?.content;
    if (!Array.isArray(hits)) return undefined;
    for (const item of hits) {
      const hit = fieldsOf(item);
      if (typeof hit?.title !== 'string' || typeof hit.url !== 'string') return undefined;
      const url = urlOf(hit.url);
      if (url !== null && sources.length < MAX_SOURCES) {
        sources.push({ title: cutText(hit.title, MAX_TITLE_CHARS), url });
      }
    }
  }
  return { kind: 'sources', query: cutText(query, MAX_QUERY_CHARS), sources };
}

function fetchOf(record: Fields): Fields | undefined {
  const url = urlOf(record.url);
  const code = countOrNull(record.code);
  const bytes = countOrNull(record.bytes);
  if (url === null || code === undefined || bytes === undefined) return undefined;
  return { kind: 'fetch', url, code, bytes };
}

function imageOf(record: Fields): Fields | undefined {
  const file = record.type === 'image' ? fieldsOf(record.file) : null;
  if (!file || !IMAGE_TYPES.has(file.type) || typeof file.base64 !== 'string') return undefined;
  const bytes = countOrNull(file.originalSize);
  if (bytes === undefined) return undefined;
  const fits = file.base64.length <= MAX_IMAGE_CHARS;
  if (fits && !BASE64.test(file.base64)) return undefined;
  return { kind: 'image', mediaType: file.type, data: fits ? file.base64 : null, bytes };
}

/** The `detail` of a `tool_end`, from the record the tool answered with (`result.result`). */
export function detailOf(tool: unknown, result: unknown): Fields | undefined {
  const record = fieldsOf(result);
  if (record === null) return undefined;
  try {
    if (tool === 'Bash') return bashOf(record);
    if (tool === 'Edit' || tool === 'Write') return patchOf(tool, record);
    if (tool === 'WebSearch') return sourcesOf(record);
    if (tool === 'WebFetch') return fetchOf(record);
    if (tool === 'Read') return imageOf(record);
  } catch {
    // A record that is not plain data: the view keeps the text.
  }
  return undefined;
}
