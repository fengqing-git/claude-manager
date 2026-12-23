// What came in below while the person read further up, counted as they would count it: what Claude
// said, and its cards. A tool it used is neither, nor what it thought.
import type { Row } from './rows';

const ARRIVALS: ReadonlySet<Row['kind']> = new Set(['assistant', 'request', 'crewCard']);

/** The row that draws item `id`; thinking on its own joins the calls that come after it. */
function holds(row: Row, id: string): boolean {
  return row.id === id || (row.kind === 'tools' && row.entries.some((entry) => entry.id === id));
}

/**
 * How many came after `seen`, the last row the person had seen, the cards they `answered`
 * themselves aside; 0 once that is not known.
 */
export function arrivalsAfter(
  rows: readonly Row[],
  seen: string | null,
  answered: ReadonlySet<string>,
): number {
  if (seen === null) return 0;
  let count = 0;
  for (let index = rows.length - 1; index >= 0; index -= 1) {
    const row = rows[index];
    if (!row) continue;
    if (holds(row, seen)) return count;
    if (ARRIVALS.has(row.kind) && !answered.has(row.id)) count += 1;
  }
  return 0;
}
