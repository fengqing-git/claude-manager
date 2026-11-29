// Where a conversation went on after it stopped while the app was away (`notice` row
// `host_ended`): a mark across the conversation between what came before and what came after,
// not a row of a reply.
import type { Row } from './rows';

export function isResumedMark(row: Row): boolean {
  return row.kind === 'notice' && row.code === 'host_ended';
}

/** Rows the app adds on its own; any other row is something the person or Claude said or did. */
function isOwnWord(row: Row): boolean {
  return row.kind === 'notice' || row.kind === 'turn_summary' || row.kind === 'worktree';
}

/**
 * Marks with nothing said between them, as after stopping twice before going on, leave only the
 * last: that is where the conversation went on.
 */
export function keepLastResumed(rows: readonly Row[]): readonly Row[] {
  const superseded = new Set<Row>();
  let open: Row | null = null;
  for (const row of rows) {
    if (isResumedMark(row)) {
      if (open) superseded.add(open);
      open = row;
    } else if (!isOwnWord(row)) {
      open = null;
    }
  }
  return superseded.size === 0 ? rows : rows.filter((row) => !superseded.has(row));
}
