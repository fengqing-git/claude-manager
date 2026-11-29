// Phase 3's samples (docs/team-dispatch.md〈第 3 階段〉): 「檔案監看跨平台」, a goal whose tasks
// must work on Linux, on Mac or on both, with the Linux＋Mac acceptance matrix 監工 set — one
// cell failed, one is old, the project's own final check beside them — and the debugging task
// it handed out; the members' records, among them a Gemini able at testing by its record and a
// Codex with too few debugging tasks to count; and the Work team that used today's hours.
import type {
  TeamGoal,
  TeamGoalMatrix,
  TeamHistoryEntry,
  TeamIntegration,
  TeamJob,
  TeamJobPlace,
  TeamMemberName,
  TeamPlacementFactor,
  TeamWork,
} from '../../types';
import { HOME, ids } from '../fixtures';
import { at, commitOf, FOLDER, merged } from './integrationSamples';
import { OUTCOME_UNIT, type OutcomeRecord } from './outcomeRecords';
import { account, agent, teamIds } from './samples';

const DAY = 24 * 60 * 60_000;

export const learningIds = {
  goal: 'o6fswt',
  inotify: 'tfw01',
  fsevents: 'tfw02',
  dedupe: 'tfw03',
  macTests: 'tfw04',
  fix: 'tfw05',
  /** Work's task that waits for tomorrow's hours. */
  deps: 'twk01',
  /** The Gemini agent on this computer. */
  gemini: 'a5gm',
} as const;

export const LEARNING_SESSION = '0192f7a0-0006-7000-8000-00000000a006';

/** What Work's team used today before the preview opened, in seconds: past its 8 hours. */
export const WORK_USED_TODAY = 8.5 * 3600;

const WATCH = `cm/goal/${learningIds.goal}`;
const HEAD = commitOf('tfw04m');
const BEFORE = commitOf('tfw03m');

export function sampleLearningGoal(now: number): TeamGoal {
  return {
    id: learningIds.goal,
    team: teamIds.app,
    folder: FOLDER,
    title: '檔案監看跨平台',
    session: LEARNING_SESSION,
    lead: account(ids.personal),
    chat: { instance: ids.personal, session: LEARNING_SESSION },
    state: 'running',
    createdAt: at(now, 7 * 60),
    updatedAt: at(now, 40),
  };
}

function place(
  role: string,
  work: TeamWork,
  worker: TeamMemberName | null,
  factors: TeamPlacementFactor[],
  now: number,
  patch: Partial<TeamJobPlace> = {},
): TeamJobPlace {
  return {
    team: teamIds.app,
    role,
    goal: learningIds.goal,
    work,
    placement: {
      step: 'role',
      role,
      ...(work.kind ? { kind: work.kind } : {}),
      ...(worker ? { worker } : {}),
      factors,
      at: at(now, 6 * 60),
    },
    ...patch,
  };
}

function job(
  id: string,
  who: TeamMemberName | null,
  patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'createdAt' | 'updatedAt'>,
): TeamJob {
  const slug = who ? (who.name.split(/\s|（/)[0] ?? 'x').toLowerCase() : 'queued';
  const isStarted = who !== null && patch.state !== 'queued';
  return {
    id,
    leader: ids.personal,
    number: 0,
    priority: 'normal',
    rank: Date.parse(patch.createdAt) * 1024,
    folder: FOLDER,
    ...(who && 'account' in who.worker ? { helper: who.worker.account } : {}),
    ...(who && 'agent' in who.worker ? { agent: who.worker.agent } : {}),
    helperName: who?.name ?? '',
    branch: isStarted ? `cm/${slug}/${id}` : '',
    worktree: isStarted ? `${FOLDER}/.claude/worktrees/cm-${slug}-${id}` : '',
    conversation: LEARNING_SESSION,
    ...patch,
  };
}

/** The goal's tasks: one per platform, one for both, the Mac tests, and the fix it handed out. */
export function sampleLearningJobs(now: number): TeamJob[] {
  const ago = (minutes: number) => at(now, minutes);
  const codex = agent('a1cx');
  const gemini = agent(learningIds.gemini);
  const done = (minutesAgo: number) => ({
    state: 'done' as const,
    createdAt: ago(6 * 60),
    updatedAt: ago(minutesAgo),
    runStartedAt: ago(minutesAgo + 50),
    runEndedAt: ago(minutesAgo + 4),
  });
  return [
    job(learningIds.inotify, account(ids.work), {
      title: 'Linux 用 inotify 監看資料夾',
      summary: '改用 inotify，遞迴監看子資料夾；超過上限時退回定時掃描並記一行警告。',
      changedFiles: 4,
      ...done(4 * 60),
      place: place(
        'coding',
        { kind: 'systems', size: 'medium', platform: 'linux' },
        account(ids.work),
        [
          { type: 'platform', platform: 'linux' },
          { type: 'headroom', percent: 55, isEstimate: false },
        ],
        now,
        { progress: { done: 3, total: 3 }, merge: merged(learningIds.inotify, now, 3 * 60 + 50) },
      ),
    }),
    job(learningIds.fsevents, codex, {
      title: 'Mac 用 FSEvents 監看資料夾',
      summary: '用 FSEvents 的檔案層級事件，合併 50 ms 內的連續變動；沙箱外的路徑一律略過。',
      changedFiles: 5,
      ...done(3 * 60),
      place: place(
        'research',
        { kind: 'systems', size: 'medium', platform: 'mac' },
        codex,
        [
          { type: 'strength', kind: 'systems' },
          { type: 'platform', platform: 'mac' },
        ],
        now,
        { progress: { done: 3, total: 3 }, merge: merged(learningIds.fsevents, now, 2 * 60 + 50) },
      ),
    }),
    job(learningIds.dedupe, codex, {
      title: '監看事件去重與合併',
      summary: '同一個檔案在 100 ms 內的事件合成一筆；Linux 與 Mac 共用同一套規則與測試。',
      changedFiles: 3,
      ...done(2 * 60),
      place: place(
        'research',
        { kind: 'algorithm', size: 'small', platform: 'linux_and_mac' },
        codex,
        [
          { type: 'record', kind: 'algorithm', firstPassPercent: 85, tasks: 7 },
          { type: 'cost', tier: 'medium', preference: 'balanced' },
        ],
        now,
        {
          progress: { done: 2, total: 2 },
          merge: merged(learningIds.dedupe, now, 110),
          // The review ended without a verdict: the reviewer said none.
          review: { reviewer: account(ids.research), round: 1, at: ago(2 * 60 + 10) },
        },
      ),
    }),
    job(learningIds.macTests, gemini, {
      title: 'Mac 上的監看整合測試',
      summary: '補上 12 個整合測試：改名、搬移、大量寫入與符號連結；全部在這台 Mac 上跑過。',
      changedFiles: 2,
      ...done(80),
      place: place(
        'testing',
        { kind: 'testing', size: 'small', platform: 'mac' },
        gemini,
        [
          { type: 'record', kind: 'testing', firstPassPercent: 83, tasks: 6 },
          { type: 'platform', platform: 'mac' },
          { type: 'cost', tier: 'low', preference: 'balanced' },
        ],
        now,
        { progress: { done: 2, total: 2 }, merge: merged(learningIds.macTests, now, 75) },
      ),
    }),
    job(learningIds.fix, null, {
      title: 'Fix the final check "unit" on mac',
      state: 'queued',
      priority: 'high',
      risk: 'medium',
      waiting: { reason: 'workers_busy' },
      createdAt: ago(40),
      updatedAt: ago(40),
      place: place(
        'coding',
        { kind: 'debugging', size: 'medium', platform: 'mac' },
        null,
        [],
        now,
        {
          placement: { step: 'role', role: 'coding', kind: 'debugging', factors: [], at: ago(40) },
        },
      ),
    }),
  ];
}

/** Work's task held by the team's hours for the day; its wait is the budget's to say. */
export function sampleBudgetJob(now: number): TeamJob {
  const { conversation: _, ...rest } = job(learningIds.deps, null, {
    title: '更新相依套件並跑完整測試',
    state: 'queued',
    waiting: { reason: 'workers_busy' },
    createdAt: at(now, 25),
    updatedAt: at(now, 25),
  });
  return {
    ...rest,
    leader: ids.work,
    folder: `${HOME}/Developer/app`,
    place: {
      team: teamIds.work,
      role: 'coding',
      work: { kind: 'chores', size: 'small' },
      placement: { step: 'role', role: 'coding', kind: 'chores', factors: [], at: at(now, 25) },
    },
  };
}

export function sampleLearningIntegration(now: number): TeamIntegration {
  const ago = (minutes: number) => at(now, minutes);
  const result = (id: string, outcome: 'passed' | 'failed', ran: number, output: string) => ({
    id,
    outcome,
    exitCode: outcome === 'passed' ? 0 : 101,
    output,
    startedAt: ago(ran + 4),
    endedAt: ago(ran),
  });
  return {
    team: teamIds.app,
    goal: learningIds.goal,
    repository: FOLDER,
    branch: WATCH,
    base: commitOf('base6'),
    head: HEAD,
    workBranch: 'main',
    synced: commitOf('base6'),
    worktree: `${FOLDER}/.claude/worktrees/cm-goal-${learningIds.goal}`,
    state: 'failed',
    finalRounds: 1,
    items: [
      merged(learningIds.inotify, now, 3 * 60 + 50),
      merged(learningIds.fsevents, now, 2 * 60 + 50),
      merged(learningIds.dedupe, now, 110),
      merged(learningIds.macTests, now, 75),
    ],
    lastCheck: {
      when: 'final',
      commit: HEAD,
      outcome: 'failed',
      results: [
        result('lint', 'passed', 60, 'Checked 318 files in 2.3s. No fixes applied.'),
        result('unit', 'passed', 55, 'test result: ok. 1,284 passed; 0 failed'),
        result('e2e', 'passed', 48, '52 passed (6m 40s)'),
        result('unit', 'failed', 44, MAC_UNIT_OUTPUT),
        result('mac-build', 'passed', 41, 'Built Claude Manager.app (universal) in 8m 12s'),
      ],
      job: learningIds.fix,
      at: ago(41),
    },
    createdAt: ago(6 * 60),
    updatedAt: ago(40),
  };
}

const MAC_UNIT_OUTPUT = [
  'running 214 tests',
  'test watch::fsevents::renames_inside_the_folder ... ok',
  'test watch::fsevents::coalesces_bursts ... FAILED',
  '',
  'failures:',
  '---- watch::fsevents::coalesces_bursts stdout ----',
  "thread 'watch::fsevents::coalesces_bursts' panicked at crates/cm-watch/src/fsevents.rs:212:9:",
  'assertion `left == right` failed: 3 events for one burst',
  '  left: 3',
  ' right: 1',
  '',
  'test result: FAILED. 213 passed; 1 failed',
].join('\n');

/**
 * The goal's matrix as 監工 set it: lint and the unit tests on both platforms, the Mac build on
 * Mac. The project's end-to-end check, which no cell names, ran beside them on Linux. Lint on
 * Mac last ran before the latest merge.
 */
export function sampleLearningMatrix(now: number): TeamGoalMatrix {
  const ago = (minutes: number) => at(now, minutes);
  const ran = (
    platform: 'linux' | 'mac',
    check: string,
    outcome: 'passed' | 'failed',
    minutesAgo: number,
    output: string,
    commit = HEAD,
  ) => ({
    platform,
    check,
    outcome,
    exitCode: outcome === 'passed' ? 0 : 101,
    output,
    commit,
    startedAt: ago(minutesAgo + 4),
    endedAt: ago(minutesAgo),
  });
  return {
    team: teamIds.app,
    goal: learningIds.goal,
    cells: [
      { platform: 'linux', check: 'lint' },
      { platform: 'mac', check: 'lint' },
      { platform: 'linux', check: 'unit' },
      { platform: 'mac', check: 'unit' },
      { platform: 'mac', check: 'mac-build' },
    ],
    setBy: 'leader',
    results: [
      ran('linux', 'lint', 'passed', 60, 'Checked 318 files in 2.3s. No fixes applied.'),
      ran('linux', 'unit', 'passed', 55, 'test result: ok. 1,284 passed; 0 failed'),
      ran('linux', 'e2e', 'passed', 48, '52 passed (6m 40s)'),
      ran('mac', 'lint', 'passed', 100, 'Checked 316 files in 2.0s. No fixes applied.', BEFORE),
      ran('mac', 'unit', 'failed', 44, MAC_UNIT_OUTPUT),
      ran('mac', 'mac-build', 'passed', 41, 'Built Claude Manager.app (universal) in 8m 12s'),
    ],
    updatedAt: ago(41),
  };
}

/** The goal's tasks' history: the review without a verdict, and the fix Claude Manager made. */
export function sampleLearningHistory(now: number): [job: string, TeamHistoryEntry[]][] {
  return [
    [
      learningIds.dedupe,
      [
        {
          kind: 'cross_review',
          round: 1,
          outcome: 'no_verdict',
          reviewer: { helper: ids.research, name: 'Research' },
          at: at(now, 2 * 60 + 10),
        },
      ],
    ],
    [learningIds.fix, [{ kind: 'created', by: 'check', priority: 'high', at: at(now, 40) }]],
  ];
}

/** Each record: tasks, accepted, first time, rounds (whole), minutes each, days since. */
function record(
  worker: TeamMemberName,
  kind: OutcomeRecord['kind'],
  group: OutcomeRecord['class'],
  counts: [tasks: number, accepted: number, firstPass: number, rounds: number, minutes: number],
  daysAgo: number,
  now: number,
): OutcomeRecord {
  const [tasks, accepted, firstPass, rounds, minutes] = counts;
  return {
    worker: worker.worker,
    class: group,
    kind,
    tasks: tasks * OUTCOME_UNIT,
    accepted: accepted * OUTCOME_UNIT,
    firstPass: firstPass * OUTCOME_UNIT,
    rounds: rounds * OUTCOME_UNIT,
    seconds: accepted * minutes * 60,
    count: tasks,
    decayedAt: now - daysAgo * DAY,
    updatedAt: now - daysAgo * DAY,
  };
}

/**
 * The members' records: Codex strong at algorithms, with two debugging tasks too few to count;
 * Gemini able at testing by its record though not strong at it; Research on two model classes;
 * Goose's testing counted but not good enough yet; Work's frontend.
 */
export function sampleOutcomeRecords(now: number): OutcomeRecord[] {
  const codex = agent('a1cx');
  const gemini = agent(learningIds.gemini);
  const research = account(ids.research);
  return [
    record(codex, 'algorithm', 'codex', [7, 7, 6, 8, 24], 1, now),
    record(codex, 'systems', 'codex', [4, 4, 3, 5, 47], 0, now),
    record(codex, 'debugging', 'codex', [2, 1, 1, 3, 30], 3, now),
    record(gemini, 'testing', 'gemini', [6, 6, 5, 7, 18], 0, now),
    record(gemini, 'chores', 'gemini', [9, 9, 9, 9, 6], 2, now),
    record(research, 'backend', 'claude_opus', [5, 5, 4, 6, 52], 4, now),
    record(research, 'docs', 'claude_sonnet', [3, 3, 1, 5, 21], 6, now),
    record(agent('a4gs'), 'testing', 'general', [4, 4, 2, 7, 33], 2, now),
    record(account(ids.work), 'frontend', 'claude_opus', [12, 11, 8, 15, 38], 1, now),
  ];
}
