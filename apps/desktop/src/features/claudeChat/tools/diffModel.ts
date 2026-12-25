import type { ToolChild } from '../chatModel';
import { type DiffStats, diffStats, lineDiff } from '../lineDiff';
import { type InputDiff, inputDiff } from '../toolActivity';
import type { ToolDetail } from '../toolDetail';

type PatchDetail = Extract<ToolDetail, { kind: 'patch' }>;

export interface DiffRow {
  /** `note` is the patch's own remark, such as `\ No newline at end of file`. */
  kind: 'add' | 'del' | 'same' | 'note';
  text: string;
  oldNumber: number | null;
  newNumber: number | null;
}

/** A line of the change, or the gap between two of its hunks. */
export type DiffEntry = DiffRow | { kind: 'break' };

export interface FileDiff {
  path: string | null;
  entries: readonly DiffEntry[];
  /** Null where nobody knows how many lines it changes. */
  stats: DiffStats | null;
  /** The file's own line numbers are known: false for a change read from the call's input. */
  hasNumbers: boolean;
  isNewFile: boolean;
  /** The lines stand for each place in the file that reads as the old ones, not for one. */
  isEverywhere: boolean;
  /** Lines the plugin left out at the end. */
  cutLines: number;
}

export const FOLD_OVER = 40;
const FOLD_HEAD = 20;
const FOLD_TAIL = 10;

function statsOf(entries: readonly DiffEntry[]): DiffStats {
  let added = 0;
  let removed = 0;
  for (const entry of entries) {
    if (entry.kind === 'add') added += 1;
    else if (entry.kind === 'del') removed += 1;
  }
  return { added, removed };
}

function hunkRows(hunk: { oldStart: number; newStart: number; lines: readonly string[] }) {
  let oldNumber = hunk.oldStart;
  let newNumber = hunk.newStart;
  return hunk.lines.map((line): DiffRow => {
    const mark = line.charAt(0);
    const text = line.slice(1);
    if (mark === '+') {
      newNumber += 1;
      return { kind: 'add', text, oldNumber: null, newNumber: newNumber - 1 };
    }
    if (mark === '-') {
      oldNumber += 1;
      return { kind: 'del', text, oldNumber: oldNumber - 1, newNumber: null };
    }
    if (mark === '\\') return { kind: 'note', text: line, oldNumber: null, newNumber: null };
    oldNumber += 1;
    newNumber += 1;
    return {
      kind: 'same',
      text: mark === ' ' ? text : line,
      oldNumber: oldNumber - 1,
      newNumber: newNumber - 1,
    };
  });
}

/** A change as the person sees it before it is made: what the call asked for, no file numbers. */
export function inputFileDiff(diff: InputDiff): FileDiff {
  const entries = diff.lines.map(
    (line): DiffRow => ({ kind: line.kind, text: line.text, oldNumber: null, newNumber: null }),
  );
  return {
    path: diff.path,
    entries,
    stats: diff.stats,
    hasNumbers: false,
    isNewFile: false,
    isEverywhere: diff.isEverywhere,
    cutLines: 0,
  };
}

/** The change as the CLI made it: its own patch, numbered on both sides, hunks apart. */
export function patchFileDiff(detail: PatchDetail, input?: unknown): FileDiff | null {
  const base = {
    path: detail.path,
    isNewFile: detail.isNewFile,
    // It has each place on lines of its own.
    isEverywhere: false,
    cutLines: detail.cutLines,
  };
  if (detail.hunks.length === 0) {
    // A new file may come without a patch: its content is the change, numbered from line one.
    const content = (input as { content?: unknown } | null)?.content;
    if (!detail.isNewFile || typeof content !== 'string') return null;
    const lines = lineDiff('', content);
    return {
      ...base,
      entries: lines.map(
        (line): DiffRow => ({
          kind: 'add',
          text: line.text,
          oldNumber: null,
          newNumber: line.number,
        }),
      ),
      stats: diffStats(lines),
      hasNumbers: true,
    };
  }
  const entries: DiffEntry[] = [];
  for (const hunk of detail.hunks) {
    if (entries.length > 0) entries.push({ kind: 'break' });
    entries.push(...hunkRows(hunk));
  }
  return { ...base, entries, stats: statsOf(entries), hasNumbers: true };
}

/** What a call changed: the CLI's patch once it is back, until then what the call asked for. */
export function toolFileDiff(item: ToolChild): FileDiff | null {
  if (item.detail?.kind === 'patch') {
    const patch = patchFileDiff(item.detail, item.input);
    if (patch) return patch;
  }
  const asked = inputDiff(item.tool, item.input);
  return asked ? inputFileDiff(asked) : null;
}

export interface DiffFold {
  head: readonly DiffEntry[];
  /** How many lines are folded away between the two. */
  hidden: number;
  tail: readonly DiffEntry[];
}

/** Over 40 lines, the first 20 and the last 10, with the middle folded between them. */
export function foldDiff(entries: readonly DiffEntry[]): DiffFold | null {
  const lineAt: number[] = [];
  entries.forEach((entry, index) => {
    if (entry.kind !== 'break') lineAt.push(index);
  });
  if (lineAt.length <= FOLD_OVER) return null;
  const headEnd = (lineAt[FOLD_HEAD - 1] ?? 0) + 1;
  const tailStart = lineAt[lineAt.length - FOLD_TAIL] ?? entries.length;
  return {
    head: entries.slice(0, headEnd),
    hidden: lineAt.length - FOLD_HEAD - FOLD_TAIL,
    tail: entries.slice(tailStart),
  };
}
