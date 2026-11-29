// The person editing a goal's acceptance matrix (docs/team-dispatch.md〈誰能設、限制〉): which
// check of the project's list runs on which platform, a check that names its own platform only
// there, the project's own final checks kept where they run unless the person moves them, and
// why the daemon refused what was sent.
import type { ApiError, TeamCheckDef, TeamMatrixCell, WorkPlatform } from '@/ipc/types';
import { finalChecksOf, homeOf, MAX_MATRIX_CELLS } from './matrixModel';
import { byPlatform } from './platforms';

/**
 * One spot of the editor's grid: in the matrix (`on`) or not (`off`); `always` where the
 * project's own final check runs whatever the matrix says; `elsewhere` where the check never
 * runs (it names another platform); `full` when the matrix has no room for another cell.
 */
export type DraftSpot = 'on' | 'off' | 'always' | 'elsewhere' | 'full';

const same = (cell: TeamMatrixCell, platform: WorkPlatform, check: string) =>
  cell.platform === platform && cell.check === check;

/** The ids of the project's own final checks (`finalChecksOf`), which run without a cell. */
export const finalIdsOf = (checks: readonly TeamCheckDef[]): ReadonlySet<string> =>
  new Set(finalChecksOf(checks).map((check) => check.id));

/** `finals`: the ids of the project's own final checks (`finalIdsOf`). */
export function draftSpot(
  draft: readonly TeamMatrixCell[],
  check: TeamCheckDef,
  platform: WorkPlatform,
  finals: ReadonlySet<string>,
): DraftSpot {
  if (check.platform && check.platform !== platform) return 'elsewhere';
  if (draft.some((cell) => same(cell, platform, check.id))) return 'on';
  // The project's own final check runs on its platform by itself, whatever other cells name it.
  if (finals.has(check.id) && homeOf(check) === platform) return 'always';
  return draft.length >= MAX_MATRIX_CELLS ? 'full' : 'off';
}

/** The draft with a spot turned on or off. */
export function toggleSpot(
  draft: readonly TeamMatrixCell[],
  check: TeamCheckDef,
  platform: WorkPlatform,
  finals: ReadonlySet<string>,
): TeamMatrixCell[] {
  const spot = draftSpot(draft, check, platform, finals);
  if (spot === 'on') return draft.filter((cell) => !same(cell, platform, check.id));
  if (spot !== 'off') return [...draft];
  if (draft.length >= MAX_MATRIX_CELLS) return [...draft];
  return [...draft, { platform, check: check.id }];
}

/**
 * Where the editor starts: the matrix's cells whose checks the project still lists, and the ids
 * it lets go of (they would only be refused).
 */
export function startDraft(
  cells: readonly TeamMatrixCell[],
  checks: readonly TeamCheckDef[],
): { draft: TeamMatrixCell[]; dropped: string[] } {
  const known = new Set(checks.map((check) => check.id));
  const draft = cells.filter((cell) => known.has(cell.check));
  const dropped = [...new Set(cells.filter((cell) => !known.has(cell.check)).map((c) => c.check))];
  return { draft, dropped };
}

/**
 * What is sent: the cells kept in the order they ran, then the new ones by the project's list
 * and platform, so an edit never reorders what 監工 or the person set before.
 */
export function cellsToSave(
  before: readonly TeamMatrixCell[],
  draft: readonly TeamMatrixCell[],
  checks: readonly TeamCheckDef[],
): TeamMatrixCell[] {
  const isIn = (list: readonly TeamMatrixCell[], cell: TeamMatrixCell) =>
    list.some((other) => same(other, cell.platform, cell.check));
  const kept = before.filter((cell) => isIn(draft, cell));
  const place = (cell: TeamMatrixCell) => checks.findIndex((check) => check.id === cell.check);
  const added = draft
    .filter((cell) => !isIn(before, cell))
    .sort(
      (first, second) =>
        place(first) - place(second) || byPlatform(first.platform, second.platform),
    );
  return [...kept, ...added];
}

/** Whether two lists name the same cells in the same order. */
export function sameCells(first: readonly TeamMatrixCell[], second: readonly TeamMatrixCell[]) {
  return (
    first.length === second.length &&
    first.every((cell, index) => {
      const other = second[index];
      return other !== undefined && same(cell, other.platform, other.check);
    })
  );
}

export type MatrixRefusalReason =
  | 'too_many'
  | 'bad_id'
  | 'unknown_check'
  | 'repeated'
  | 'platform_mismatch'
  | 'platform_unavailable'
  | 'no_member_for_platform';

const REASONS: ReadonlySet<string> = new Set<MatrixRefusalReason>([
  'too_many',
  'bad_id',
  'unknown_check',
  'repeated',
  'platform_mismatch',
  'platform_unavailable',
  'no_member_for_platform',
]);

export interface MatrixRefusal {
  reason: MatrixRefusalReason | 'other';
  /** The cell at fault, as it was sent; none for too many. */
  cell: TeamMatrixCell | null;
}

/** Why `teams.setGoalMatrix` refused the cells it was sent, when it says so about them. */
export function matrixRefusalOf(
  error: ApiError,
  sent: readonly TeamMatrixCell[],
): MatrixRefusal | null {
  if (error.code !== 'invalid_request' || error.params?.field !== 'cells') return null;
  const reason = error.params.reason ?? '';
  const index = Number(error.params.index);
  const cell = error.params.index !== undefined && Number.isInteger(index) ? sent[index] : null;
  return {
    reason: REASONS.has(reason) ? (reason as MatrixRefusalReason) : 'other',
    cell: cell ?? null,
  };
}
