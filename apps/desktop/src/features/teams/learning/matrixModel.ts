// A goal's acceptance matrix (驗收矩陣, docs/team-dispatch.md〈驗收矩陣〉) as the 協作 page reads
// it: which check runs on which platform at the final acceptance, how each last ended and
// whether that is still about the branch's head, and the project's own final checks no cell
// names, which run anyway.
import type {
  TeamCheckDef,
  TeamCheckOutcome,
  TeamGoalMatrix,
  TeamIntegration,
  TeamMatrixResult,
  TeamsProject,
  WorkPlatform,
} from '@/ipc/types';
import { byPlatform, runnablePlatforms } from './platforms';

/** `MAX_MATRIX_CELLS`: a goal's matrix has at most this many cells. */
export const MAX_MATRIX_CELLS = 16;

/** A cell of the matrix, or one of the project's own final checks no cell names. */
export type MatrixSource = 'cell' | 'project';

/** How a spot last ended; `not_run` before the final acceptance first ran it. */
export type SpotOutcome = TeamCheckOutcome | 'not_run';

export interface MatrixSpot {
  platform: WorkPlatform;
  check: string;
  source: MatrixSource;
  result: TeamMatrixResult | null;
  outcome: SpotOutcome;
  /** Its result ran before the branch's latest merge: it says nothing of the head. */
  isStale: boolean;
}

export interface MatrixRow {
  check: string;
  source: MatrixSource;
  spots: Partial<Record<WorkPlatform, MatrixSpot>>;
}

export interface MatrixTally {
  total: number;
  /** Passed on the head. */
  passed: number;
  /** Failed or timed out on the head. */
  failed: number;
  /** Could not run on the head (its check left the list). */
  didNotRun: number;
  /** Not run since the latest merge. */
  stale: number;
  /** Never run. */
  notRun: number;
}

/** A project's final check that names a platform this computer cannot run checks on. */
export interface AwayRow {
  check: string;
  platform: WorkPlatform;
}

export interface MatrixView {
  columns: WorkPlatform[];
  /** The matrix's own checks, in the order of its cells. */
  rows: MatrixRow[];
  /** The project's own final checks no cell names: they run anyway, each where it says. */
  projectRows: MatrixRow[];
  /** …and those this computer cannot run: skipped, as phase 2 skips them, and never counted. */
  awayRows: AwayRow[];
  /** 監工 set it last. */
  isLeaderSet: boolean;
  tally: MatrixTally;
}

const keyOf = (platform: WorkPlatform, check: string) => `${platform}\n${check}`;

/** Where a check runs by itself: its own platform, else the git account's Linux. */
export const homeOf = (check: Pick<TeamCheckDef, 'platform'>): WorkPlatform =>
  check.platform ?? 'linux';

/**
 * The project's own final checks, as the daemon picks them with or without a matrix (phase 2's
 * rule): those whose `when` has `final`, else — a project whose list came from the old single
 * command has only `default` — its `task` ones; none means every merged branch passes as it is.
 */
export function finalChecksOf(checks: readonly TeamCheckDef[] | undefined): TeamCheckDef[] {
  const list = checks ?? [];
  const finals = list.filter((check) => check.when.includes('final'));
  return finals.length > 0 ? finals : list.filter((check) => check.when.includes('task'));
}

/** The final checks that run here: those naming a platform this computer cannot are skipped. */
export function runnableFinalChecksOf(
  checks: readonly TeamCheckDef[] | undefined,
  here?: WorkPlatform,
): TeamCheckDef[] {
  const runnable = runnablePlatforms(here);
  return finalChecksOf(checks).filter((check) => runnable.includes(homeOf(check)));
}

/** A matrix that has cells; the event with none says it was removed. */
export function goalMatrix(
  list: readonly TeamGoalMatrix[] | null | undefined,
  goal: string,
): TeamGoalMatrix | null {
  return list?.find((one) => one.goal === goal && one.cells.length > 0) ?? null;
}

const trimmed = (path: string) => path.replace(/[\\/]+$/, '');

/** Whether `folder` is `root` or inside it. */
function isWithin(folder: string, root: string): boolean {
  const inner = trimmed(folder);
  const outer = trimmed(root);
  return inner === outer || inner.startsWith(`${outer}/`) || inner.startsWith(`${outer}\\`);
}

/**
 * The goal's own repository's integration branch, which the matrix is run on: the one whose
 * folder holds the goal's, else the only one there is.
 */
export function matrixIntegration(
  integrations: readonly TeamIntegration[],
  folder: string,
): TeamIntegration | undefined {
  const holding = integrations
    .filter((one) => isWithin(folder, one.repository))
    .sort((first, second) => second.repository.length - first.repository.length);
  return holding[0] ?? (integrations.length === 1 ? integrations[0] : undefined);
}

/** The goal's project: the deepest of the team's projects that holds its folder. */
export function goalProject(
  projects: readonly TeamsProject[] | undefined,
  folder: string,
): TeamsProject | undefined {
  return (projects ?? [])
    .filter((project) => isWithin(folder, project.folder))
    .sort((first, second) => second.folder.length - first.folder.length)[0];
}

function spotOf(
  platform: WorkPlatform,
  check: string,
  source: MatrixSource,
  result: TeamMatrixResult | undefined,
  head: string | undefined,
): MatrixSpot {
  return {
    platform,
    check,
    source,
    result: result ?? null,
    outcome: result?.outcome ?? 'not_run',
    isStale: result !== undefined && head !== undefined && result.commit !== head,
  };
}

function rowsOf(spots: readonly MatrixSpot[]): MatrixRow[] {
  const rows: MatrixRow[] = [];
  for (const spot of spots) {
    let row = rows.find((one) => one.check === spot.check);
    if (!row) {
      row = { check: spot.check, source: spot.source, spots: {} };
      rows.push(row);
    }
    row.spots[spot.platform] = spot;
  }
  return rows;
}

function tallyOf(spots: readonly MatrixSpot[]): MatrixTally {
  const tally: MatrixTally = {
    total: spots.length,
    passed: 0,
    failed: 0,
    didNotRun: 0,
    stale: 0,
    notRun: 0,
  };
  for (const spot of spots) {
    if (spot.isStale) tally.stale += 1;
    else if (spot.outcome === 'passed') tally.passed += 1;
    else if (spot.outcome === 'failed' || spot.outcome === 'timed_out') tally.failed += 1;
    else if (spot.outcome === 'did_not_run') tally.didNotRun += 1;
    else tally.notRun += 1;
  }
  return tally;
}

/**
 * The matrix as its table shows it. Rows are checks (the cells' first, in their order; then the
 * project's own final checks no cell names, from its list and from the last run), columns are
 * Linux and this computer (and any other platform a cell or result names), and each spot is
 * its latest result, stale when it ran on another commit than `head`.
 */
export function matrixView(
  matrix: TeamGoalMatrix,
  {
    head,
    checks,
    here,
  }: {
    head: string | undefined;
    /** The goal's project's list; unknown until read. */
    checks: readonly TeamCheckDef[] | undefined;
    here?: WorkPlatform;
  },
): MatrixView {
  const results = new Map<string, TeamMatrixResult>();
  for (const result of matrix.results ?? []) {
    results.set(keyOf(result.platform, result.check), result);
  }
  // A cell covers a project's final check only on its own platform: on another, the check still
  // runs where it says by itself.
  const seen = new Set<string>();
  const cellSpots: MatrixSpot[] = [];
  for (const cell of matrix.cells) {
    const key = keyOf(cell.platform, cell.check);
    if (seen.has(key)) continue;
    seen.add(key);
    cellSpots.push(spotOf(cell.platform, cell.check, 'cell', results.get(key), head));
  }
  const runnable = runnablePlatforms(here);
  const projectSpots: MatrixSpot[] = [];
  const awayRows: AwayRow[] = [];
  for (const check of finalChecksOf(checks)) {
    const key = keyOf(homeOf(check), check.id);
    if (seen.has(key)) continue;
    seen.add(key);
    if (runnable.includes(homeOf(check))) {
      projectSpots.push(spotOf(homeOf(check), check.id, 'project', results.get(key), head));
    } else awayRows.push({ check: check.id, platform: homeOf(check) });
  }
  // What the last run did beyond them: the project's final checks as they were then.
  for (const [key, result] of results) {
    if (seen.has(key)) continue;
    seen.add(key);
    projectSpots.push(spotOf(result.platform, result.check, 'project', result, head));
  }
  const spots = [...cellSpots, ...projectSpots];
  const columns = [...new Set([...runnable, ...spots.map((spot) => spot.platform)])].sort(
    byPlatform,
  );
  return {
    columns,
    rows: rowsOf(cellSpots),
    projectRows: rowsOf(projectSpots),
    awayRows,
    isLeaderSet: matrix.setBy === 'leader',
    tally: tallyOf(spots),
  };
}

/** The spots of a view in the order the table reads them, rows across then down. */
export function spotsOf(view: Pick<MatrixView, 'columns' | 'rows' | 'projectRows'>): MatrixSpot[] {
  return [...view.rows, ...view.projectRows].flatMap((row) =>
    view.columns.flatMap((platform) => row.spots[platform] ?? []),
  );
}

export const spotKey = (spot: Pick<MatrixSpot, 'platform' | 'check'>) =>
  keyOf(spot.platform, spot.check);
