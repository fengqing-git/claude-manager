import type { DevLogLine, DevLogs, PluginLogLevel } from '@/ipc/types';

/** The most lines kept while a log is followed; the oldest go first. */
export const KEPT_LINES = 5000;

export const LEVELS: readonly PluginLogLevel[] = ['debug', 'info', 'warn', 'error'];

/** A line as the view keeps it; `gapBefore` when the lines just before it were no longer kept. */
export interface BookLine extends DevLogLine {
  gapBefore?: boolean;
}

/** A plugin's log as followed so far. */
export interface LogBook {
  lines: readonly BookLine[];
  /** The newest `seq` the daemon had: the next question asks for the lines after it. */
  last: number;
  /** Counts each time the view starts over: a cleared screen, a log begun again. */
  generation: number;
  isCleared: boolean;
}

const EMPTY_BOOK: LogBook = { lines: [], last: 0, generation: 0, isCleared: false };

/**
 * `book` with the answer to `after` added. Lines it holds already stay out, and when the daemon
 * no longer had the lines in between, the first new one says so.
 */
export function withAnswer(
  book: LogBook | undefined,
  answer: DevLogs,
  after: number | undefined,
): LogBook {
  const base = book ?? EMPTY_BOOK;
  const fresh = answer.lines.filter((line) => line.seq > base.last);
  const last = Math.max(base.last, answer.last);
  if (fresh.length === 0) return last === base.last ? base : { ...base, last };
  const added: readonly BookLine[] =
    after !== undefined && answer.skipped
      ? fresh.map((line, index) => (index === 0 ? { ...line, gapBefore: true } : line))
      : fresh;
  const lines = [...base.lines, ...added];
  return { ...base, lines: lines.length > KEPT_LINES ? lines.slice(-KEPT_LINES) : lines, last };
}

/** Nothing on screen; lines written from now on still come in. */
export function cleared(book: LogBook): LogBook {
  return { ...book, lines: [], generation: book.generation + 1, isCleared: true };
}

/** The daemon counts from 1 again: what was followed belongs to a log that is gone. */
export function begunAgain(book: LogBook | undefined): LogBook {
  return { ...EMPTY_BOOK, generation: (book?.generation ?? 0) + 1 };
}

export interface LogFilter {
  text: string;
  levels: ReadonlySet<PluginLogLevel>;
}

export const NO_FILTER: LogFilter = { text: '', levels: new Set(LEVELS) };

export function isFiltered({ text, levels }: LogFilter): boolean {
  return text.trim() !== '' || levels.size < LEVELS.length;
}

export function withLevel(
  levels: ReadonlySet<PluginLogLevel>,
  level: PluginLogLevel,
  isShown: boolean,
): ReadonlySet<PluginLogLevel> {
  const next = new Set(levels);
  if (isShown) next.add(level);
  else next.delete(level);
  return next;
}

/** What a search finds: its words as typed, in any case; `null` when there is nothing to find. */
export function finderOf(text: string): RegExp | null {
  const wanted = text.trim();
  return wanted ? new RegExp(wanted.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'giu') : null;
}

/** The lines the filter keeps; a gap before a line it leaves out moves to the next one kept. */
export function matchingLines(lines: readonly BookLine[], filter: LogFilter): readonly BookLine[] {
  if (!isFiltered(filter)) return lines;
  const finder = finderOf(filter.text);
  const kept: BookLine[] = [];
  let gap = false;
  for (const line of lines) {
    gap ||= line.gapBefore === true;
    if (!filter.levels.has(line.level)) continue;
    if (finder && line.message.search(finder) < 0) continue;
    kept.push(Boolean(line.gapBefore) === gap ? line : { ...line, gapBefore: gap });
    gap = false;
  }
  return kept;
}

export interface FoundPart {
  text: string;
  isFound: boolean;
  /** Where it starts in the text, which tells it from the other parts. */
  at: number;
}

/** `text` cut where `finder` finds something, so the words found can be marked. */
export function partsOf(text: string, finder: RegExp): FoundPart[] {
  const parts: FoundPart[] = [];
  let from = 0;
  for (const match of text.matchAll(finder)) {
    const at = match.index ?? 0;
    if (at > from) parts.push({ text: text.slice(from, at), isFound: false, at: from });
    parts.push({ text: match[0], isFound: true, at });
    from = at + match[0].length;
  }
  if (from < text.length) parts.push({ text: text.slice(from), isFound: false, at: from });
  return parts;
}

/** The lines as plain text, one a line, with a marked line where some were no longer kept. */
export function asText(lines: readonly BookLine[], gap: string): string {
  return lines
    .map((line) => {
      const text = `${line.at} ${line.level.toUpperCase()} ${line.message}`;
      return line.gapBefore ? `--- ${gap} ---\n${text}` : text;
    })
    .join('\n');
}
