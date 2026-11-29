// What Grep and Glob found, read from their text: the CLI types neither result, so the shapes are
// the ones its text takes (`path:line:text` with `path-line-text` around them, `path:count`, or
// bare paths). Anything else is not a result list and stays plain output.

export interface SearchLine {
  number: number;
  text: string;
  /** A line around a match, not a match itself. */
  isContext: boolean;
}

export interface SearchFile {
  path: string;
  lines: readonly SearchLine[];
  /** How many matches the file has, when that is all the search told. */
  count: number | null;
}

export interface SearchResults {
  files: readonly SearchFile[];
  /** Matching lines, or matches counted, in all. */
  matchCount: number;
  /** The CLI's own remarks, such as that the results were cut. */
  notes: readonly string[];
}

const MAX_PATH_CHARS = 4096;
const HEADER = /^Found \d+ (?:files?|match(?:es)?|lines?|results?|occurrences?)\b/i;
const NOTE = /^(?:\(.*\)|\[.*\])$/;
const MATCH = /^(.+?):(\d{1,9}):(.*)$/;
const COUNT = /^(.+):(\d{1,9})$/;
const CONTEXT = /^-(\d{1,9})-(.*)$/;

/** A path as these tools print one: no colon, no edge spaces, and recognisably a file's. */
export function looksLikePath(text: string): boolean {
  if (text.length === 0 || text.length > MAX_PATH_CHARS || text !== text.trim()) return false;
  // biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are the target.
  if (/[:\u0000-\u001f\u007f]/.test(text)) return false;
  if (/^(?:\/|~\/|\.{1,2}\/)/.test(text)) return true;
  return !/\s/.test(text) && (text.includes('/') || /\.[A-Za-z0-9_-]{1,12}$/.test(text));
}

type Parsed =
  | { kind: 'match' | 'context'; path: string; number: number; text: string }
  | { kind: 'count'; path: string; count: number }
  | { kind: 'path'; path: string }
  | { kind: 'note'; text: string }
  | { kind: 'skip' };

function contextOf(line: string, known: ReadonlySet<string>): Parsed | null {
  for (let at = line.indexOf('-'); at > 0; at = line.indexOf('-', at + 1)) {
    const path = line.slice(0, at);
    if (!known.has(path)) continue;
    const match = CONTEXT.exec(line.slice(at));
    if (match) return { kind: 'context', path, number: Number(match[1]), text: match[2] ?? '' };
  }
  return null;
}

function parseLine(line: string, index: number, known: ReadonlySet<string>): Parsed | null {
  if (line.trim() === '' || line === '--') return { kind: 'skip' };
  if (index === 0 && HEADER.test(line)) return { kind: 'skip' };
  if (NOTE.test(line.trim())) return { kind: 'note', text: line.trim() };
  const match = MATCH.exec(line);
  if (match?.[1] && looksLikePath(match[1])) {
    return { kind: 'match', path: match[1], number: Number(match[2]), text: match[3] ?? '' };
  }
  const count = COUNT.exec(line);
  if (count?.[1] && looksLikePath(count[1])) {
    return { kind: 'count', path: count[1], count: Number(count[2]) };
  }
  const context = contextOf(line, known);
  if (context) return context;
  return looksLikePath(line) ? { kind: 'path', path: line } : null;
}

/** The files and lines in a search's text; null when the text is not a list of them. */
export function parseSearchResults(text: string): SearchResults | null {
  const lines = text.split('\n').map((line) => line.replace(/\r$/, ''));
  const known = new Set<string>();
  for (const line of lines) {
    const match = MATCH.exec(line);
    if (match?.[1] && looksLikePath(match[1])) known.add(match[1]);
  }
  const files = new Map<string, { path: string; lines: SearchLine[]; count: number | null }>();
  const notes: string[] = [];
  let matchCount = 0;
  let first = 0;
  while (first < lines.length && lines[first]?.trim() === '') first += 1;
  for (let index = first; index < lines.length; index += 1) {
    const parsed = parseLine(lines[index] ?? '', index - first, known);
    if (parsed === null) return null;
    if (parsed.kind === 'skip') continue;
    if (parsed.kind === 'note') {
      notes.push(parsed.text);
      continue;
    }
    const file = files.get(parsed.path) ?? { path: parsed.path, lines: [], count: null };
    files.set(parsed.path, file);
    if (parsed.kind === 'match' || parsed.kind === 'context') {
      file.lines.push({
        number: parsed.number,
        text: parsed.text,
        isContext: parsed.kind === 'context',
      });
      if (parsed.kind === 'match') matchCount += 1;
    } else if (parsed.kind === 'count') {
      file.count = (file.count ?? 0) + parsed.count;
      matchCount += parsed.count;
    }
  }
  if (files.size === 0) return null;
  return { files: [...files.values()], matchCount, notes };
}

/** The folder every path shares, to say once above them; empty when they share none. */
export function commonFolder(paths: readonly string[]): string {
  const [head, ...rest] = paths;
  if (head === undefined) return '';
  let folder = head.slice(0, head.lastIndexOf('/') + 1);
  for (const path of rest) {
    while (folder && !path.startsWith(folder)) {
      folder = folder.slice(0, folder.slice(0, -1).lastIndexOf('/') + 1);
    }
  }
  return folder === '/' ? '' : folder;
}
