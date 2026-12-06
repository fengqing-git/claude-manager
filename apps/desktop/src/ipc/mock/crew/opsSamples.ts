// Waits, jobs, changes and a report of the mock's 協作 (docs/crew.md).
import type {
  CrewDiffFile,
  CrewDiffHunk,
  CrewJob,
  CrewReportCard,
  CrewTask,
  CrewTaskDiff,
  CrewWatch,
} from '../../types';
import { HOME } from '../fixtures';
import { crewIds, FOLDER, goalIds } from './samples';

const MINUTE = 60_000;

const from = (now: number) => (minutes: number) => new Date(now + minutes * MINUTE).toISOString();

export function sampleWatches(now: number): CrewWatch[] {
  const at = from(now);
  const of = { project: crewIds.app, goal: goalIds.signIn };
  return [
    {
      ...of,
      id: 'w00002',
      condition: { kind: 'log', path: `${FOLDER}/ci.log`, contains: 'BUILD SUCCESSFUL' },
      note: 'CI 跑完就併',
      deadline: at(20 * 60),
      state: 'pending',
      at: at(-12),
    },
    {
      ...of,
      id: 'w00004',
      condition: { kind: 'time', at: at(25) },
      note: '再看一次預覽站台',
      deadline: at(25),
      state: 'pending',
      at: at(-5),
    },
    {
      ...of,
      id: 'w00003',
      condition: { kind: 'time', at: at(-30) },
      deadline: at(-30),
      state: 'met',
      detail: '時間到了',
      at: at(-90),
      endedAt: at(-30),
    },
  ];
}

export function sampleJobs(now: number): CrewJob[] {
  const at = from(now);
  const of = { project: crewIds.app, goal: goalIds.signIn };
  return [
    {
      ...of,
      id: 'j00001',
      task: 't00003',
      command: 'cargo test -p auth',
      state: 'running',
      startedAt: at(-2),
      tail: '   Compiling auth v0.1.0\nrunning 12 tests\ntest lockout::five_failures ... ok',
      pid: 48213,
      log: `${HOME}/Library/Application Support/dev.zoe.claude-manager.dev/jobs/j00001.log`,
    },
    {
      ...of,
      id: 'j00002',
      command: 'pnpm --filter desktop build',
      state: 'exited',
      exitCode: 0,
      startedAt: at(-34),
      endedAt: at(-30),
      tail: '✓ built in 3m 51s',
      pid: 47120,
    },
    {
      ...of,
      id: 'j00003',
      command: './scripts/watch-ci.sh',
      isDetached: true,
      state: 'lost',
      startedAt: at(-300),
      endedAt: at(-200),
    },
  ];
}

const FILES: readonly CrewDiffFile[] = [
  { path: 'src/auth/session.rs', status: 'modified', added: 120, removed: 8 },
  { path: 'src/auth/limit.rs', status: 'added', added: 70, removed: 0 },
  { path: 'apps/desktop/src/features/auth/SignIn.tsx', status: 'modified', added: 14, removed: 6 },
  { path: 'docs/auth.md', from: 'docs/login.md', status: 'renamed', added: 2, removed: 2 },
  { path: 'assets/sign-in.png', status: 'added', isBinary: true },
];

const HUNKS: Readonly<Record<string, readonly CrewDiffHunk[]>> = {
  'src/auth/session.rs': [
    {
      oldStart: 18,
      oldLines: 6,
      newStart: 18,
      newLines: 8,
      lines: [
        ' use std::time::Instant;',
        ' ',
        ' pub struct Session {',
        '     pub user: UserId,',
        '-    pub expires: SystemTime,',
        '+    pub expires: Instant,',
        '+    pub refresh: Option<Token>,',
        '+    pub failures: u32,',
        ' }',
      ],
    },
    {
      oldStart: 41,
      oldLines: 7,
      newStart: 43,
      newLines: 8,
      lines: [
        '     pub fn refresh(&mut self, now: Instant) -> Result<Token, AuthError> {',
        '-        if now > self.expires {',
        '-            return Err(AuthError::Expired);',
        '-        }',
        '+        if now >= self.expires || self.failures >= MAX_FAILURES {',
        '+            return Err(AuthError::SignInAgain);',
        '+        }',
        '         let token = Token::new();',
        '+        self.failures = 0;',
        '         self.refresh = Some(token.clone());',
        '         Ok(token)',
      ],
    },
  ],
  'src/auth/limit.rs': [
    {
      oldStart: 0,
      oldLines: 0,
      newStart: 1,
      newLines: 6,
      lines: [
        '+//! Locks a sign-in after too many failures.',
        '+',
        '+use std::time::Duration;',
        '+',
        '+pub const MAX_FAILURES: u32 = 5;',
        '+pub const LOCKOUT: Duration = Duration::from_secs(15 * 60);',
      ],
    },
  ],
};

const OTHER_HUNKS: readonly CrewDiffHunk[] = [
  {
    oldStart: 1,
    oldLines: 3,
    newStart: 1,
    newLines: 3,
    lines: [' # 登入', '-用密碼登入。', '+用密碼或第三方帳號登入。', ' '],
  },
];

/** A task's changes, as `crew.taskDiff` answers. */
export function sampleDiff(task: CrewTask, path?: string): CrewTaskDiff {
  const files = task.changes ? FILES.slice(0, Math.max(2, task.changes.files)) : [];
  const file = files.find((each) => each.path === path);
  const hunks = file && !file.isBinary ? (HUNKS[file.path] ?? OTHER_HUNKS) : [];
  return {
    task: task.id,
    files: structuredClone(files),
    ...(file ? { path: file.path } : {}),
    hunks: structuredClone([...hunks]),
    isBinary: file?.isBinary ?? false,
    isCut: false,
    ...(task.changes ? { base: 'a1c9e07', head: 'b7d31f2' } : {}),
  };
}

export function sampleCard(
  now: number,
  patch: Partial<CrewReportCard> & Pick<CrewReportCard, 'standing' | 'conclusion'>,
): CrewReportCard {
  return { at: from(now)(-2), ...patch };
}
