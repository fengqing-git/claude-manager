// A task's changes as the 改動 view shows them: the lines a comment may sit on, and the one
// message the comments go back as.
import type { TFunction } from 'i18next';
import { type DiffRow, type FileDiff, patchFileDiff } from '@/features/claudeChat/tools/diffModel';
import type { CrewDiffFile, CrewDiffHunk } from '@/ipc/types';

/** A line of a file: by its new number, or by its old one when the change removed it. */
export interface LineRef {
  path: string;
  side: 'new' | 'old';
  line: number;
}

export interface LineComment extends LineRef {
  /** The line as it read, quoted when the comment is sent. */
  quote: string;
  text: string;
}

const MAX_QUOTE_CHARS = 160;

/** `a/b/c.rs` as its folder and its name. */
export function splitPath(path: string): { folder: string; name: string } {
  const cut = path.lastIndexOf('/');
  return { folder: path.slice(0, cut + 1), name: path.slice(cut + 1) };
}

export function lineRef(path: string, row: DiffRow): LineRef | null {
  if (row.kind === 'note') return null;
  if (row.newNumber !== null) return { path, side: 'new', line: row.newNumber };
  return row.oldNumber === null ? null : { path, side: 'old', line: row.oldNumber };
}

export const lineKey = ({ path, side, line }: LineRef): string => `${path}\u0000${side}${line}`;

export function fileDiffOf(file: CrewDiffFile, hunks: readonly CrewDiffHunk[]): FileDiff | null {
  return patchFileDiff({
    kind: 'patch',
    path: file.path,
    hunks,
    isNewFile: file.status === 'added',
    cutLines: 0,
  });
}

/** In the files' own order, then by line; a file no longer listed comes last. */
export function orderedComments(
  comments: Readonly<Record<string, LineComment>>,
  files: readonly CrewDiffFile[],
): LineComment[] {
  const order = new Map(files.map((file, index) => [file.path, index]));
  const rank = (path: string) => order.get(path) ?? files.length;
  return Object.values(comments).sort(
    (a, b) => rank(a.path) - rank(b.path) || a.path.localeCompare(b.path) || a.line - b.line,
  );
}

/** What a message may hold: of control characters only line breaks and tabs. */
function plain(text: string): string {
  return text.replace(/\p{Cc}/gu, (char) => (char === '\n' || char === '\t' ? char : ''));
}

function quoted(line: string): string {
  const text = plain(line).replaceAll('\t', '  ').trim();
  return text.length > MAX_QUOTE_CHARS ? `${text.slice(0, MAX_QUOTE_CHARS)}…` : text;
}

/** The one message line comments and the overall note go back as. */
export function sendBackMessage(
  t: TFunction,
  comments: readonly LineComment[],
  note: string,
): string {
  const parts = comments.map((comment, index) => {
    const where = t(
      comment.side === 'old'
        ? 'crewTask.changes.message.lineOld'
        : 'crewTask.changes.message.lineNew',
      { path: comment.path, line: comment.line },
    );
    const quote = quoted(comment.quote);
    return [`${index + 1}. ${where}`, quote ? `> ${quote}` : '', comment.text.trim()]
      .filter(Boolean)
      .join('\n');
  });
  const overall = note.trim();
  if (overall) parts.push(t('crewTask.changes.message.overall', { note: overall }));
  return plain([t('crewTask.changes.message.intro'), ...parts].join('\n\n'));
}
