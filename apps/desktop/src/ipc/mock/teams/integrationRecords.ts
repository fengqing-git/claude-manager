// What phase 2's samples keep beyond their tasks (docs/team-dispatch.md): the three goals'
// integration branches with their last checks, the tasks' history (cross reviews with their
// findings, an escalation, Claude Manager's own tasks) and the feed's lines.
import type { TeamActivity, TeamHistoryEntry, TeamIntegration } from '../../types';
import { ids } from '../fixtures';
import {
  at,
  commitOf,
  conflictItem,
  FOLDER,
  integrationIds,
  merged,
  signedItem,
} from './integrationSamples';
import { account, agent, goalIds, teamIds } from './samples';

export function sampleIntegrations(now: number): TeamIntegration[] {
  const ago = (minutes: number) => at(now, minutes);
  return [
    {
      team: teamIds.app,
      goal: integrationIds.goal,
      repository: FOLDER,
      branch: `cm/goal/${integrationIds.goal}`,
      base: commitOf('base5'),
      head: commitOf('tmw01m'),
      workBranch: 'main',
      synced: commitOf('base5'),
      worktree: `${FOLDER}/.claude/worktrees/cm-goal-${integrationIds.goal}`,
      state: 'conflict',
      items: [merged(integrationIds.stored, now, 68), conflictItem(now)],
      lastCheck: {
        when: 'merge',
        commit: commitOf('tmw01m'),
        outcome: 'passed',
        job: integrationIds.stored,
        results: [
          {
            id: 'lint',
            outcome: 'passed',
            exitCode: 0,
            output: 'Finished `dev` profile in 41.2s\nChecked 312 files in 2.1s. No fixes applied.',
            startedAt: ago(69.5),
            endedAt: ago(68.2),
          },
        ],
        at: ago(68),
      },
      createdAt: ago(5 * 60 - 2),
      updatedAt: ago(50),
    },
    {
      team: teamIds.app,
      goal: goalIds.release,
      repository: FOLDER,
      branch: `cm/goal/${goalIds.release}`,
      base: commitOf('base4'),
      head: commitOf('tops2m'),
      workBranch: 'main',
      synced: commitOf('base4'),
      state: 'passed',
      items: [merged(integrationIds.released, now, 9 * 60 - 5)],
      lastCheck: {
        when: 'final',
        commit: commitOf('tops2m'),
        outcome: 'passed',
        results: [
          {
            id: 'e2e',
            outcome: 'passed',
            exitCode: 0,
            output: '48 passed (6m 12s)',
            startedAt: ago(9 * 60 - 6),
            endedAt: ago(9 * 60 - 12),
          },
          {
            id: 'mac-build',
            outcome: 'passed',
            exitCode: 0,
            output: 'Built Claude Manager.app (universal) in 8m 40s',
            startedAt: ago(9 * 60 - 12),
            endedAt: ago(9 * 60 - 21),
          },
        ],
        at: ago(9 * 60 - 21),
      },
      createdAt: ago(10 * 60),
      updatedAt: ago(9 * 60 - 21),
    },
    {
      team: teamIds.app,
      goal: goalIds.signing,
      repository: FOLDER,
      branch: `cm/goal/${goalIds.signing}`,
      base: commitOf('base3'),
      head: commitOf('tsg01m'),
      workBranch: 'main',
      synced: commitOf('base3'),
      worktree: `${FOLDER}/.claude/worktrees/cm-goal-${goalIds.signing}`,
      state: 'failed',
      finalRounds: 1,
      items: [signedItem(now)],
      lastCheck: {
        when: 'final',
        commit: commitOf('tsg01m'),
        outcome: 'failed',
        results: [
          {
            id: 'e2e',
            outcome: 'failed',
            exitCode: 1,
            output: [
              '  ✓ installer › opens the setup window (2.1s)',
              '  ✘ installer › signs the uninstaller (31.0s)',
              '',
              '    Error: signtool exited with 0x80090003',
              '      at sign (e2e/installer.spec.ts:88:11)',
              '',
              '  1 failed, 47 passed (6m 02s)',
            ].join('\n'),
            startedAt: ago(2 * 60 + 58),
            endedAt: ago(2 * 60 + 52),
          },
        ],
        at: ago(2 * 60 + 52),
      },
      createdAt: ago(5 * 60),
      updatedAt: ago(2 * 60 + 52),
    },
  ];
}

/** What happened to the sample tasks beyond their creation, as `team.history` keeps it. */
export function sampleIntegrationHistory(now: number): [job: string, TeamHistoryEntry[]][] {
  const ago = (minutes: number) => at(now, minutes);
  const byCheck = (minutesAgo: number): TeamHistoryEntry => ({
    kind: 'created',
    by: 'check',
    priority: 'high',
    at: ago(minutesAgo),
  });
  return [
    [
      integrationIds.conflicted,
      [
        {
          kind: 'cross_review',
          round: 1,
          outcome: 'pass',
          reviewer: { agent: 'a2cl', name: 'Claude Code（本機）' },
          summary: '通道切分清楚，舊通道的相容處理也有測試。',
          job: 'tmwr1',
          at: ago(55),
        },
        {
          kind: 'merge',
          outcome: 'conflict',
          branch: `cm/goal/${integrationIds.goal}`,
          commit: commitOf('tmw02c'),
          conflictFiles: ['crates/cm-desktop/src/window/mod.rs', 'apps/desktop/src/ipc/router.ts'],
          integrationJob: integrationIds.integrating,
          at: ago(50),
        },
      ],
    ],
    [
      integrationIds.reviewed,
      [
        {
          kind: 'cross_review',
          round: 1,
          outcome: 'changes',
          reviewer: { agent: 'a1cx', name: 'Codex' },
          summary: '選單與快捷鍵大致沒問題，有三處要改。',
          findings: [
            {
              text: '「移到新視窗」在只有一個分頁時也能按，會開出空的舊視窗。',
              file: 'apps/desktop/src/menu/windowMenu.ts',
              line: 42,
            },
            {
              text: '⌘⇧N 和現有的「新目標」快捷鍵衝突。',
              file: 'apps/desktop/src/app/shortcuts.ts',
              line: 118,
            },
            { text: '選單項目沒有 Windows 的對應寫法（Ctrl 與 Alt 的順序）。' },
          ],
          job: 'tmwr2',
          at: ago(30),
        },
      ],
    ],
    [
      integrationIds.escalated,
      [
        {
          kind: 'review',
          round: 1,
          by: 'leader',
          verdict: 'sent_back',
          text: '拖到視窗外時要開新視窗，現在什麼都沒發生。',
          at: ago(2 * 60),
        },
        {
          kind: 'review',
          round: 2,
          by: 'leader',
          verdict: 'sent_back',
          text: '拖放後原視窗的分頁沒有移除。',
          at: ago(27),
        },
        {
          kind: 'escalated',
          level: 2,
          rejections: 2,
          from: { helper: ids.work, name: 'Work' },
          at: ago(26),
        },
      ],
    ],
    [integrationIds.integrating, [byCheck(49)]],
    [integrationIds.reviewer, [byCheck(12)]],
    [integrationIds.debugging, [byCheck(2 * 60 + 50)]],
  ];
}

/** The feed's lines for the samples, oldest first. */
export function sampleIntegrationActivity(now: number): Omit<TeamActivity, 'seq'>[] {
  const ago = (minutes: number) => at(now, minutes);
  const goal = integrationIds.goal;
  const branch = `cm/goal/${goal}`;
  return [
    {
      at: ago(9 * 60 - 5),
      role: 'operations',
      job: integrationIds.released,
      goal: goalIds.release,
      worker: account(ids.research),
      what: { kind: 'merged', branch: `cm/goal/${goalIds.release}` },
    },
    {
      at: ago(9 * 60 - 21),
      goal: goalIds.release,
      what: { kind: 'finalChecked', passed: true },
    },
    {
      at: ago(3 * 60),
      role: 'operations',
      job: integrationIds.signed,
      goal: goalIds.signing,
      worker: account(ids.research),
      what: { kind: 'merged', branch: `cm/goal/${goalIds.signing}` },
    },
    {
      at: ago(2 * 60 + 52),
      goal: goalIds.signing,
      what: { kind: 'finalChecked', passed: false },
    },
    {
      at: ago(68),
      role: 'coding',
      job: integrationIds.stored,
      goal,
      worker: account(ids.research),
      what: { kind: 'merged', branch },
    },
    {
      at: ago(55),
      role: 'research',
      job: integrationIds.conflicted,
      goal,
      worker: agent('a2cl'),
      what: { kind: 'crossReviewed', outcome: 'pass', round: 1 },
    },
    {
      at: ago(50),
      role: 'research',
      job: integrationIds.conflicted,
      goal,
      what: { kind: 'mergeStopped', cause: 'conflict', files: 2 },
    },
    {
      at: ago(30),
      role: 'ui_design',
      job: integrationIds.reviewed,
      goal,
      worker: agent('a1cx'),
      what: { kind: 'crossReviewed', outcome: 'changes', round: 1 },
    },
    {
      at: ago(26),
      role: 'coding',
      job: integrationIds.escalated,
      goal,
      worker: account(ids.research),
      what: { kind: 'escalated', level: 2 },
    },
    {
      at: ago(26),
      role: 'coding',
      job: integrationIds.escalated,
      goal,
      worker: account(ids.research),
      what: {
        kind: 'handedOver',
        from: account(ids.work),
        cause: 'escalated',
        contextKept: true,
      },
    },
  ];
}
