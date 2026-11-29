import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { sampleChecks } from '@/ipc/mock/teams/checks';
import {
  learningIds,
  sampleLearningIntegration,
  sampleLearningJobs,
  sampleLearningMatrix,
} from '@/ipc/mock/teams/learningSamples';
import type { TeamCheckDef, TeamGoalMatrix, TeamIntegration } from '@/ipc/types';
import { fixTaskFor } from './matrixFix';
import {
  finalChecksOf,
  goalMatrix,
  goalProject,
  type MatrixView,
  matrixIntegration,
  matrixView,
  runnableFinalChecksOf,
  spotsOf,
} from './matrixModel';
import { spotLabel, tallyWords } from './matrixWords';

const t = i18n.t;
const now = Date.parse('2026-11-28T10:00:00Z');
const matrix = sampleLearningMatrix(now);
const integration = sampleLearningIntegration(now);
const checks = sampleChecks();
const list = (items: readonly string[]) => items.join('、');
const view = (one: TeamGoalMatrix = matrix, head = integration.head) =>
  matrixView(one, { head, checks, here: 'mac' });
const cell = (shown: MatrixView, check: string, platform: 'linux' | 'mac' | 'windows') =>
  [...shown.rows, ...shown.projectRows].find((row) => row.check === check)?.spots[platform];

describe('a goal’s acceptance matrix', () => {
  it('lays its checks out by Linux and this computer, in the order of its cells', () => {
    const shown = view();
    expect(shown.columns).toEqual(['linux', 'mac']);
    expect(shown.rows.map((row) => row.check)).toEqual(['lint', 'unit', 'mac-build']);
    expect(Object.keys(shown.rows[2]?.spots ?? {})).toEqual(['mac']);
    expect(matrixView(matrix, { head: integration.head, checks, here: 'windows' }).columns).toEqual(
      ['linux', 'mac', 'windows'],
    );
  });

  it('marks a result from before the branch’s latest merge as old, whatever it said', () => {
    expect(cell(view(), 'lint', 'mac')).toMatchObject({ outcome: 'passed', isStale: true });
    expect(cell(view(), 'lint', 'linux')).toMatchObject({ outcome: 'passed', isStale: false });
    expect(cell(view(), 'unit', 'mac')).toMatchObject({ outcome: 'failed', isStale: false });
    // Without a head nothing can be called old.
    const headless = matrixView(matrix, { head: undefined, checks, here: 'mac' });
    expect(cell(headless, 'lint', 'mac')?.isStale).toBe(false);
  });

  it('shows the project’s own final checks no cell names, from its list and its last run', () => {
    const shown = view();
    expect(shown.projectRows.map((row) => [row.check, Object.keys(row.spots)])).toEqual([
      ['e2e', ['linux']],
    ]);
    expect(cell(shown, 'e2e', 'linux')).toMatchObject({ source: 'project', outcome: 'passed' });
    // Not run yet: the list says it will, on its own platform.
    const fresh = view({ ...matrix, results: [] });
    expect(cell(fresh, 'e2e', 'linux')).toMatchObject({ source: 'project', outcome: 'not_run' });
    // A final check the list dropped since still shows what its last run said.
    const gone = matrixView(matrix, {
      head: integration.head,
      checks: checks.filter((check) => check.id !== 'e2e'),
    });
    expect(gone.projectRows.map((row) => row.check)).toEqual(['e2e']);
    // A cell naming the check takes it out of the project's own.
    const named = view({
      ...matrix,
      cells: [...matrix.cells, { platform: 'linux', check: 'e2e' }],
    });
    expect(named.projectRows).toEqual([]);
    expect(cell(named, 'e2e', 'linux')?.source).toBe('cell');
  });

  it('takes a project without final checks to run its task checks at the end, as phase 2 does', () => {
    // A list from the old single command: only `default`, run after each task. Setting a matrix
    // must not make its final acceptance vanish.
    const migrated = checks.filter((one) => one.id === 'default');
    const shown = matrixView(
      { ...matrix, cells: [{ platform: 'mac', check: 'lint' }], results: [] },
      { head: integration.head, checks: migrated, here: 'mac' },
    );
    expect(shown.projectRows.map((row) => [row.check, Object.keys(row.spots)])).toEqual([
      ['default', ['linux']],
    ]);
    // A cell on Mac for it does not cover its Linux run, which goes on by itself.
    const onMac = matrixView(
      { ...matrix, cells: [{ platform: 'mac', check: 'default' }], results: [] },
      { head: integration.head, checks: migrated, here: 'mac' },
    );
    expect(onMac.rows.map((row) => [row.check, Object.keys(row.spots)])).toEqual([
      ['default', ['mac']],
    ]);
    expect(onMac.projectRows.map((row) => [row.check, Object.keys(row.spots)])).toEqual([
      ['default', ['linux']],
    ]);
    // A cell on Linux does: it is the matrix's own then.
    const onLinux = matrixView(
      { ...matrix, cells: [{ platform: 'linux', check: 'default' }], results: [] },
      { head: integration.head, checks: migrated, here: 'mac' },
    );
    expect(onLinux.projectRows).toEqual([]);
    // A project with final checks of its own: those, not its task checks.
    expect(view().projectRows.map((row) => row.check)).not.toContain('default');
  });

  it('says quietly that this computer does not run a final check meant for another', () => {
    const windowsOnly: TeamCheckDef = {
      id: 'win-installer',
      name: 'Windows 安裝程式',
      command: 'just installer',
      timeoutMinutes: 30,
      platform: 'windows',
      when: ['final'],
    };
    const shown = matrixView(matrix, {
      head: integration.head,
      checks: [...checks, windowsOnly],
      here: 'mac',
    });
    expect(shown.awayRows).toEqual([{ check: 'win-installer', platform: 'windows' }]);
    // No column for it, and it never counts.
    expect(shown.columns).toEqual(['linux', 'mac']);
    expect(shown.tally).toEqual(view().tally);
    expect(spotsOf(shown).some((spot) => spot.check === 'win-installer')).toBe(false);
    // On a Windows PC it runs like the others.
    const onWindows = matrixView(matrix, {
      head: integration.head,
      checks: [...checks, windowsOnly],
      here: 'windows',
    });
    expect(onWindows.awayRows).toEqual([]);
    expect(onWindows.projectRows.map((row) => row.check)).toContain('win-installer');
    // Nor does the branch count it as a check the final acceptance runs.
    expect(runnableFinalChecksOf([windowsOnly], 'mac')).toEqual([]);
    expect(runnableFinalChecksOf([windowsOnly], 'windows')).toEqual([windowsOnly]);
  });

  it('says when 監工 set it, and not when the person did', () => {
    expect(view().isLeaderSet).toBe(true);
    expect(view({ ...matrix, setBy: 'user' }).isLeaderSet).toBe(false);
    expect(view({ ...matrix, setBy: undefined }).isLeaderSet).toBe(false);
  });

  it('counts its spots in a phrase, the failures first', () => {
    expect(view().tally).toEqual({
      total: 6,
      passed: 4,
      failed: 1,
      didNotRun: 0,
      stale: 1,
      notRun: 0,
    });
    expect(tallyWords(view().tally, t, list)).toEqual({
      text: '4／6 通過，1 格沒過、1 格是舊的',
      tone: 'warn',
    });
    const passed = view({
      ...matrix,
      results: matrix.results?.map((result) => ({
        ...result,
        outcome: 'passed' as const,
        commit: integration.head ?? '',
      })),
    });
    expect(tallyWords(passed.tally, t, list)).toEqual({ text: '每一格都通過', tone: 'ok' });
    expect(tallyWords(view({ ...matrix, results: [] }).tally, t, list)).toEqual({
      text: '還沒跑過',
      tone: 'quiet',
    });
  });

  it('names each spot for a screen reader, old ones said to be old', () => {
    const spots = spotsOf(view());
    expect(spots).toHaveLength(6);
    const lintMac = spots.find((spot) => spot.check === 'lint' && spot.platform === 'mac');
    expect(lintMac && spotLabel(lintMac, 'Lint 與型別檢查', t)).toBe(
      'Mac，Lint 與型別檢查：通過，是舊的結果',
    );
  });

  it('finds the goal’s own repository’s branch and project, and its matrix when it has cells', () => {
    const other: TeamIntegration = { ...integration, repository: '/elsewhere' };
    expect(matrixIntegration([other, integration], `${integration.repository}/crates`)).toBe(
      integration,
    );
    expect(matrixIntegration([other], '/nowhere')).toBe(other);
    expect(matrixIntegration([other, integration], '/nowhere')).toBeUndefined();
    const projects = [
      { team: 'g', folder: integration.repository, checkTimeoutMinutes: 10, checks },
      { team: 'g', folder: `${integration.repository}/apps`, checkTimeoutMinutes: 10 },
    ];
    expect(goalProject(projects, `${integration.repository}/apps/desktop`)?.folder).toBe(
      `${integration.repository}/apps`,
    );
    expect(goalProject(projects, `${integration.repository}-old`)).toBeUndefined();
    expect(goalMatrix([matrix], learningIds.goal)).toBe(matrix);
    expect(goalMatrix([{ ...matrix, cells: [] }], learningIds.goal)).toBeNull();
    expect(goalMatrix(null, learningIds.goal)).toBeNull();
  });

  it('knows what the final acceptance runs without a matrix: final checks, else task ones', () => {
    expect(finalChecksOf(checks).map((check) => check.id)).toEqual(['e2e', 'mac-build']);
    const tasksOnly = checks.filter((check) => !check.when.includes('final'));
    expect(finalChecksOf(tasksOnly).map((check) => check.id)).toEqual(['default', 'lint', 'unit']);
    expect(finalChecksOf([])).toEqual([]);
    expect(finalChecksOf(undefined)).toEqual([]);
  });

  it('names the debugging task of the platform that failed, by the check, its platform or title', () => {
    const jobs = sampleLearningJobs(now);
    expect(fixTaskFor(integration, jobs, 'mac')?.id).toBe(learningIds.fix);
    expect(fixTaskFor(integration, jobs, 'linux')).toBeUndefined();
    // An older daemon names none on the check: the title says which platform it fixes.
    const unnamed = { ...integration, lastCheck: { ...integration.lastCheck, job: undefined } };
    const titled = jobs.map((job) =>
      job.id === learningIds.fix && job.place
        ? { ...job, place: { ...job.place, work: { kind: 'debugging' as const } } }
        : job,
    );
    expect(fixTaskFor(unnamed as TeamIntegration, titled, 'mac')?.id).toBe(learningIds.fix);
    expect(fixTaskFor({ ...integration, state: 'passed', lastCheck: undefined }, jobs, 'mac')).toBe(
      undefined,
    );
  });
});
