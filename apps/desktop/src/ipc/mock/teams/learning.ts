// Platforms and learning as the daemon answers them (docs/team-dispatch.md〈第 3 階段〉), close
// enough to try the interface on: each goal's acceptance matrix (`teams.goalMatrices`,
// `teams.setGoalMatrix` with every refusal, the `teams.goalMatrix` event, the final acceptance
// run again when the cells change), the members' records (`teams.outcomes`, credited when a
// task is accepted), and a team's hours for the day, which hold its tasks back once used.
import { CLASS_DEFAULTS, PROFILE_CLASSES, WORK_KINDS } from '@/features/teams/dispatch/defaults';
import { nextMidnight } from '@/features/teams/learning/budget';
import { runnablePlatforms } from '@/features/teams/learning/platforms';
import type { Methods } from '../../methods';
import type {
  Team,
  TeamActivity,
  TeamCheckDef,
  TeamCheckResult,
  TeamGoal,
  TeamGoalMatrix,
  TeamJob,
  TeamJobState,
  TeamMatrixCell,
  TeamMatrixResult,
  TeamMemberRef,
  TeamWaiting,
  TeamWorkerProfile,
} from '../../types';
import type { MockRuntime } from '../runtime';
import type { MockIntegrations } from './integration';
import { type OutcomeRecord, statOf, withOutcome } from './outcomeRecords';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

type LearningMethod = 'teams.goalMatrices' | 'teams.setGoalMatrix' | 'teams.outcomes';

/** What platforms and learning need of the teams' mock. */
export interface LearningHost {
  runtime: MockRuntime;
  teams(): readonly Team[];
  goals(): readonly TeamGoal[];
  jobs(): readonly TeamJob[];
  profiles(): TeamWorkerProfile[];
  /** The goal folder's project's check list. */
  checks(team: string, folder: string): TeamCheckDef[];
  integrations: MockIntegrations;
  addActivity(team: string, entry: Omit<TeamActivity, 'seq'>): void;
}

const GOAL_ID = /^o[a-z0-9]{5}$/;
const CHECK_ID = /^[a-z0-9_-]{1,32}$/;
const MAX_MATRIX_CELLS = 16;
const RUNNING: ReadonlySet<TeamJobState> = new Set(['starting', 'working', 'pausing']);
/** How long the mock takes over a final acceptance, so the table can be seen filling in. */
const FINAL_RUN_MS = 2400;

const keyOf = (worker: TeamMemberRef) =>
  'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;

const sameCells = (first: readonly TeamMatrixCell[], second: readonly TeamMatrixCell[]) =>
  first.length === second.length &&
  first.every(
    (cell, index) =>
      cell.platform === second[index]?.platform && cell.check === second[index]?.check,
  );

/**
 * The project's own final checks, phase 2's way: those whose `when` has `final`, else its `task`
 * ones (a list from the old single command has only `default`).
 */
function projectFinals(list: readonly TeamCheckDef[]): TeamCheckDef[] {
  const finals = list.filter((check) => check.when.includes('final'));
  return finals.length > 0 ? finals : list.filter((check) => check.when.includes('task'));
}

/** A path inside `root`, or `root` itself. */
const isWithin = (folder: string, root: string) =>
  folder === root || folder.startsWith(`${root}/`) || folder.startsWith(`${root}\\`);

export class MockLearning {
  private readonly matrices = new Map<string, TeamGoalMatrix>();
  private records: OutcomeRecord[] = [];
  /** Hours each team used today before the mock knew its tasks: midnight and seconds. */
  private readonly usedBefore = new Map<string, { day: number; seconds: number }>();
  /** Every task's state as last seen, to tell an acceptance from a task seen done. */
  private readonly states = new Map<string, TeamJobState>();
  private readonly credited = new Set<string>();

  constructor(private readonly host: LearningHost) {
    this.remember();
    this.followJobs();
  }

  /**
   * Notes how every task stands now, so a later change to `done` reads as an acceptance: tasks
   * seeded while no client listened sent no event.
   */
  remember(): void {
    for (const job of this.host.jobs()) {
      if (!this.states.has(job.id)) this.states.set(job.id, job.state);
    }
  }

  handlers(): { [M in LearningMethod]: Handler<M> } {
    return {
      'teams.goalMatrices': ({ team }) => {
        this.team(team);
        return structuredClone([...this.matrices.values()].filter((one) => one.team === team));
      },
      'teams.setGoalMatrix': ({ goal, cells }) => this.setMatrix(goal, cells),
      'teams.outcomes': ({ team }) => this.outcomes(team),
    };
  }

  /** The preview's matrices, as if they were always there. */
  seedMatrix(matrix: TeamGoalMatrix): void {
    this.matrices.set(matrix.goal, structuredClone(matrix));
  }

  seedRecords(records: readonly OutcomeRecord[]): void {
    this.records = [...this.records, ...structuredClone(records)];
  }

  /** What a team ran today before its tasks here: counted until the next midnight. */
  countHoursUsed(team: string, seconds: number): void {
    const day = new Date(this.host.runtime.now());
    day.setHours(0, 0, 0, 0);
    this.usedBefore.set(team, { day: day.getTime(), seconds });
  }

  /**
   * Seconds the team's task runs took today, from this computer's midnight: each run's part
   * since then, one still running up to now, runs side by side each counted.
   */
  usedSeconds(team: string): number {
    const now = this.host.runtime.now();
    const midnight = new Date(now);
    midnight.setHours(0, 0, 0, 0);
    const before = this.usedBefore.get(team);
    let used = before?.day === midnight.getTime() ? before.seconds : 0;
    for (const job of this.host.jobs()) {
      if (job.place?.team !== team || !job.runStartedAt) continue;
      const start = Math.max(Date.parse(job.runStartedAt), midnight.getTime());
      const end = job.runEndedAt
        ? Date.parse(job.runEndedAt)
        : RUNNING.has(job.state)
          ? now
          : start;
      if (end > start) used += (end - start) / 1000;
    }
    return used;
  }

  /** `budget_reached` until the next midnight, once the team used the hours it allows a day. */
  budgetWait(team: Team): TeamWaiting | null {
    const hours = team.dispatch?.dailyRunHours;
    if (!hours || this.usedSeconds(team.id) < hours * 3600) return null;
    return {
      reason: 'budget_reached',
      until: nextMidnight(this.host.runtime.now()).toISOString(),
    };
  }

  private team(id: string): Team {
    return (
      this.host.teams().find((team) => team.id === id) ??
      this.host.runtime.fail('not_found', `team ${id} was not found`, {
        what: 'team',
        reference: id,
      })
    );
  }

  private setMatrix(goal: string, cells: TeamMatrixCell[]): TeamGoalMatrix {
    const runtime = this.host.runtime;
    if (!GOAL_ID.test(goal)) runtime.fail('invalid_request', 'not a goal id', { field: 'goal' });
    const found =
      this.host.goals().find((one) => one.id === goal) ??
      runtime.fail('not_found', `goal ${goal} was not found`, { reference: goal });
    const team = this.team(found.team);
    const folder = found.folder ?? team.folders[0] ?? '';
    const list = this.host.checks(team.id, folder);
    this.checkCells(cells, list);
    const before = this.matrices.get(goal);
    if (sameCells(before?.cells ?? [], cells)) {
      return structuredClone(before ?? { team: team.id, goal, cells: [] });
    }
    const next: TeamGoalMatrix =
      cells.length === 0
        ? { team: team.id, goal, cells: [], updatedAt: runtime.timestamp() }
        : {
            team: team.id,
            goal,
            cells: structuredClone(cells),
            setBy: 'user',
            updatedAt: runtime.timestamp(),
          };
    if (cells.length === 0) this.matrices.delete(goal);
    else this.matrices.set(goal, next);
    runtime.emit({ event: 'teams.goalMatrix', data: structuredClone(next) });
    this.runAgain(found, folder, list);
    return structuredClone(next);
  }

  /** `checked_cells` for the person: no `served`, the first cell at fault refuses all. */
  private checkCells(cells: readonly TeamMatrixCell[], list: readonly TeamCheckDef[]): void {
    const runtime = this.host.runtime;
    if (cells.length > MAX_MATRIX_CELLS) {
      runtime.fail('invalid_request', `a goal's matrix has at most ${MAX_MATRIX_CELLS} cells`, {
        field: 'cells',
        reason: 'too_many',
      });
    }
    const runnable = runnablePlatforms();
    const seen = new Set<string>();
    cells.forEach((cell, index) => {
      const refuse = (reason: string, message: string): never =>
        runtime.fail('invalid_request', `cell ${index + 1}: ${message}`, {
          field: 'cells',
          reason,
          index: String(index),
        });
      if (!CHECK_ID.test(cell.check)) {
        refuse('bad_id', 'a check id is 1 to 32 of a-z, 0-9, - and _');
      }
      const check =
        list.find((one) => one.id === cell.check) ??
        refuse(
          'unknown_check',
          `the project has no check "${cell.check}"; only the user adds checks`,
        );
      const key = `${cell.platform}\n${cell.check}`;
      if (seen.has(key)) refuse('repeated', `${cell.platform} / ${cell.check} is named twice`);
      seen.add(key);
      if (check.platform && check.platform !== cell.platform) {
        refuse('platform_mismatch', `the check "${cell.check}" runs on ${check.platform} only`);
      }
      if (!runnable.includes(cell.platform)) {
        refuse('platform_unavailable', `this computer cannot run checks on ${cell.platform}`);
      }
    });
  }

  /**
   * The cells changed: a goal whose final acceptance had passed or failed runs it again on its
   * own repository's head — its cells, then the project's own final checks no cell names, where
   * this computer can run them. The mock's checks all pass.
   */
  private runAgain(goal: TeamGoal, folder: string, list: readonly TeamCheckDef[]): void {
    const integration = this.host.integrations
      .ofGoal(goal.id)
      .filter((one) => isWithin(folder, one.repository))
      .sort((first, second) => second.repository.length - first.repository.length)[0];
    if (!integration?.head || (integration.state !== 'passed' && integration.state !== 'failed')) {
      return;
    }
    const head = integration.head;
    this.host.integrations.put({ ...integration, state: 'checking' });
    this.host.runtime.schedule(FINAL_RUN_MS, () => {
      const current = this.host.integrations.find(goal.id, integration.repository);
      if (current?.state !== 'checking' || current.head !== head) return;
      const cells = this.matrices.get(goal.id)?.cells ?? [];
      // A cell covers a project's final check only on its own platform.
      const covered = new Set(cells.map((cell) => `${cell.platform}\n${cell.check}`));
      const runnable = runnablePlatforms();
      const spots = [
        ...cells,
        ...projectFinals(list)
          .map((check) => ({ platform: check.platform ?? 'linux', check: check.id }))
          // Phase 2 skips a check this computer cannot run; so does the matrix.
          .filter(
            (spot) =>
              !covered.has(`${spot.platform}\n${spot.check}`) && runnable.includes(spot.platform),
          ),
      ];
      const end = this.host.runtime.now();
      const results: TeamMatrixResult[] = spots.map((spot, index) => ({
        platform: spot.platform,
        check: spot.check,
        outcome: 'passed',
        exitCode: 0,
        output: `${spot.check}: ok`,
        commit: head,
        startedAt: new Date(end - (spots.length - index) * 1000).toISOString(),
        endedAt: new Date(end - (spots.length - index - 1) * 1000).toISOString(),
      }));
      const matrix = this.matrices.get(goal.id);
      if (matrix) {
        const next = { ...matrix, results, updatedAt: this.host.runtime.timestamp() };
        this.matrices.set(goal.id, next);
        this.host.runtime.emit({ event: 'teams.goalMatrix', data: structuredClone(next) });
      }
      const checked: TeamCheckResult[] = results.map((result) => ({
        id: result.check,
        outcome: result.outcome,
        exitCode: result.exitCode,
        output: result.output,
        startedAt: result.startedAt,
        endedAt: result.endedAt,
      }));
      this.host.integrations.put({
        ...current,
        state: 'passed',
        lastCheck: {
          when: 'final',
          commit: head,
          outcome: 'passed',
          results: checked,
          at: this.host.runtime.timestamp(),
        },
      });
      this.host.addActivity(goal.team, {
        at: this.host.runtime.timestamp(),
        goal: goal.id,
        what: { kind: 'finalChecked', passed: true },
      });
    });
  }

  /** Each record decayed to now: the team's members' (every role), else every worker's. */
  private outcomes(team: string | undefined) {
    let members: ReadonlySet<string> | null = null;
    if (team !== undefined) {
      members = new Set(
        this.team(team).roles.flatMap((role) => role.members.map((one) => keyOf(one.worker))),
      );
    }
    const profiles = this.host.profiles();
    const now = this.host.runtime.now();
    return this.records
      .flatMap((record) => {
        const key = keyOf(record.worker);
        if (members && !members.has(key)) return [];
        const at = profiles.findIndex((profile) => keyOf(profile.worker) === key);
        const profile = profiles[at];
        if (!profile) return [];
        const strengths = profile.custom?.strengths ?? CLASS_DEFAULTS[record.class].strengths;
        return [{ at, stat: statOf(record, strengths, now) }];
      })
      .sort(
        (first, second) =>
          first.at - second.at ||
          PROFILE_CLASSES.indexOf(first.stat.class) - PROFILE_CLASSES.indexOf(second.stat.class) ||
          WORK_KINDS.indexOf(first.stat.kind) - WORK_KINDS.indexOf(second.stat.kind),
      )
      .map((one) => one.stat);
  }

  /** A task accepted: its last member's record for its kind gains an outcome. */
  private followJobs(): void {
    this.host.runtime.subscribe((event) => {
      if (event.event !== 'team.job') return;
      const job = event.data;
      // What else is there was as it is now before this change.
      for (const other of this.host.jobs()) {
        if (other.id !== job.id && !this.states.has(other.id))
          this.states.set(other.id, other.state);
      }
      const before = this.states.get(job.id);
      this.states.set(job.id, job.state);
      if (before === undefined || before === 'done' || job.state !== 'done') return;
      this.credit(job);
    });
  }

  private credit(job: TeamJob): void {
    const place = job.place;
    const kind = place?.work?.kind ?? place?.placement?.kind;
    const worker: TeamMemberRef | null = job.helper
      ? { account: job.helper }
      : job.agent
        ? { agent: job.agent }
        : null;
    if (!place?.team || place.isLegacy || place.reviews || !kind || !worker) return;
    const turn = `${job.id}/${job.round ?? 0}`;
    if (this.credited.has(turn)) return;
    this.credited.add(turn);
    const profile = this.host.profiles().find((one) => keyOf(one.worker) === keyOf(worker));
    if (!profile) return;
    const rounds = 1 + (job.round ?? 0);
    const started = Date.parse(job.runStartedAt ?? '');
    const ended = Date.parse(job.runEndedAt ?? '');
    const seconds = Number.isFinite(started) && ended > started ? (ended - started) / 1000 : 0;
    const now = this.host.runtime.now();
    const at = this.records.findIndex(
      (record) =>
        keyOf(record.worker) === keyOf(worker) &&
        record.class === profile.class &&
        record.kind === kind,
    );
    const existing: OutcomeRecord = this.records[at] ?? {
      worker,
      class: profile.class,
      kind,
      tasks: 0,
      accepted: 0,
      firstPass: 0,
      rounds: 0,
      seconds: 0,
      count: 0,
      decayedAt: now,
      updatedAt: now,
    };
    const next = withOutcome(
      existing,
      { isAccepted: true, isFirstPass: rounds === 1, rounds, seconds },
      now,
    );
    this.records = at < 0 ? [...this.records, next] : this.records.with(at, next);
  }
}
