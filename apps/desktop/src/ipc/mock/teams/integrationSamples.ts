// Large projects' tasks as the browser preview shows them (docs/team-dispatch.md, phase 2; the
// branches, history and feed are in `integrationRecords.ts`): 「桌面版多視窗」
// mid-integration — one task merged, one stopped on a conflict with its integration task at
// work, one under cross review in round 2, one escalated to another member, one waiting on an
// area lock — plus 「0.1.47 發布前檢查」 whose final checks passed and 「Windows 安裝程式簽章」 whose
// final checks failed and handed out a debugging task.
import type {
  TeamGoal,
  TeamJob,
  TeamJobPlace,
  TeamMemberName,
  TeamMergeItem,
  TeamPlacement,
  TeamPlacementFactor,
  WorkKind,
} from '../../types';
import { HOME, ids } from '../fixtures';
import { account, agent, goalIds, teamIds } from './samples';

const MINUTE = 60_000;
export const FOLDER = `${HOME}/Developer/claude-manager`;

/** The ids of the phase 2 samples, for tests and the preview. */
export const integrationIds = {
  goal: 'o5mwin',
  stored: 'tmw01',
  conflicted: 'tmw02',
  reviewed: 'tmw03',
  escalated: 'tmw04',
  locked: 'tmw05',
  integrating: 'tmw06',
  reviewer: 'tmw07',
  signed: 'tsg01',
  debugging: 'tsg02',
  released: 'tops2',
} as const;

export const INTEGRATION_SESSION = '0192f7a0-0006-7000-8000-00000000a005';

/** A commit as git names it: 40 hex digits, from a short seed. */
export function commitOf(seed: string): string {
  let hex = '';
  for (const char of seed) hex += char.charCodeAt(0).toString(16).padStart(2, '0');
  return hex.padEnd(40, '0').slice(0, 40);
}

export const at = (now: number, minutesAgo: number) =>
  new Date(now - minutesAgo * MINUTE).toISOString();

export function sampleIntegrationGoal(now: number): TeamGoal {
  return {
    id: integrationIds.goal,
    team: teamIds.app,
    folder: FOLDER,
    title: '桌面版多視窗',
    session: INTEGRATION_SESSION,
    lead: account(ids.personal),
    chat: { instance: ids.personal, session: INTEGRATION_SESSION },
    state: 'running',
    createdAt: at(now, 6 * 60),
    updatedAt: at(now, 2),
  };
}

export function merged(job: string, now: number, minutesAgo: number): TeamMergeItem {
  return {
    job,
    state: 'merged',
    commit: commitOf(`${job}c`),
    queuedAt: at(now, minutesAgo + 2),
    at: at(now, minutesAgo),
    mergeCommit: commitOf(`${job}m`),
  };
}

export function conflictItem(now: number): TeamMergeItem {
  return {
    job: integrationIds.conflicted,
    state: 'conflict',
    commit: commitOf('tmw02c'),
    queuedAt: at(now, 52),
    at: at(now, 50),
    conflictFiles: ['crates/cm-desktop/src/window/mod.rs', 'apps/desktop/src/ipc/router.ts'],
    integrationJob: integrationIds.integrating,
    rounds: 1,
  };
}

export function signedItem(now: number): TeamMergeItem {
  return merged(integrationIds.signed, now, 3 * 60);
}

/** Where a sample task of the integration goal sits. */
function place(role: string, milestone: string | null, patch: Partial<TeamJobPlace> = {}) {
  return {
    team: teamIds.app,
    role,
    goal: integrationIds.goal,
    work: {
      kind: role === 'ui_design' ? ('ui_design' as const) : ('frontend' as const),
      size: 'medium' as const,
      ...(milestone ? { milestone } : {}),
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
    conversation: INTEGRATION_SESSION,
    ...patch,
  };
}

const WINDOWS = '視窗管理';
const DRAG = '跨視窗拖放';

/** Where dispatch put a sample task and why, as the 安排 block reads it. */
function placed(
  role: string,
  kind: WorkKind,
  worker: TeamMemberName | null,
  factors: TeamPlacementFactor[],
  at: string,
  patch: Partial<TeamPlacement> = {},
): TeamPlacement {
  return { step: 'role', role, kind, ...(worker ? { worker } : {}), factors, at, ...patch };
}

/** The tasks of 「桌面版多視窗」 and 「Windows 安裝程式簽章」. */
export function sampleIntegrationJobs(now: number): TeamJob[] {
  const ago = (minutes: number) => at(now, minutes);
  const codex = agent('a1cx');
  return [
    job(integrationIds.stored, account(ids.research), {
      title: '視窗狀態存進資料庫',
      state: 'done',
      summary: '每個視窗的位置、大小與分頁存進 window_state；啟動時照存的樣子打開。',
      changedFiles: 5,
      createdAt: ago(5 * 60),
      updatedAt: ago(70),
      runStartedAt: ago(5 * 60 - 2),
      runEndedAt: ago(80),
      place: place('coding', WINDOWS, {
        progress: { done: 3, total: 3 },
        placement: placed(
          'coding',
          'backend',
          account(ids.research),
          [
            { type: 'strength', kind: 'backend' },
            { type: 'headroom', percent: 60, isEstimate: false },
          ],
          ago(5 * 60),
        ),
        merge: merged(integrationIds.stored, now, 68),
      }),
    }),
    job(integrationIds.conflicted, codex, {
      title: '多視窗的 IPC 通道',
      state: 'done',
      summary: '每個視窗一條通道，訊息帶視窗編號；舊的單一通道留作相容。',
      changedFiles: 7,
      createdAt: ago(5 * 60),
      updatedAt: ago(50),
      runStartedAt: ago(5 * 60 - 1),
      runEndedAt: ago(60),
      noteKind: 'merge_conflict',
      place: place('research', WINDOWS, {
        progress: { done: 4, total: 4 },
        placement: placed(
          'research',
          'frontend',
          codex,
          [
            { type: 'engine', engine: 'codex' },
            { type: 'headroom', percent: 65, isEstimate: true },
          ],
          ago(5 * 60),
          { step: 'borrowed' },
        ),
        review: {
          reviewer: agent('a2cl'),
          round: 1,
          verdict: 'pass',
          at: ago(55),
        },
        merge: conflictItem(now),
      }),
    }),
    job(integrationIds.reviewed, account(ids.personal), {
      title: '視窗選單與快捷鍵',
      state: 'review',
      summary: '新增「視窗」選單：新視窗 ⌘N、移到新視窗、合併所有視窗；快捷鍵照 macOS 慣例。',
      changedFiles: 4,
      createdAt: ago(5 * 60),
      updatedAt: ago(12),
      runStartedAt: ago(40),
      runEndedAt: ago(14),
      round: 1,
      place: place('ui_design', WINDOWS, {
        progress: { done: 3, total: 3 },
        placement: placed(
          'ui_design',
          'ui_design',
          account(ids.personal),
          [{ type: 'onlyChoice' }, { type: 'strength', kind: 'ui_design' }],
          ago(5 * 60),
        ),
        review: {
          reviewer: codex,
          job: integrationIds.reviewer,
          round: 2,
          at: ago(12),
        },
      }),
    }),
    job(integrationIds.escalated, account(ids.research), {
      title: '拖放分頁到新視窗',
      state: 'working',
      step: 'Edit apps/desktop/src/features/dnd/tabDrag.ts',
      changedFiles: 3,
      createdAt: ago(4 * 60),
      updatedAt: ago(1),
      runStartedAt: ago(25),
      round: 2,
      place: place('coding', DRAG, {
        progress: { done: 1, total: 4 },
        handovers: 1,
        placement: placed(
          'coding',
          'frontend',
          account(ids.research),
          [
            { type: 'strength', kind: 'frontend' },
            { type: 'cost', tier: 'high', preference: 'balanced' },
          ],
          ago(26),
        ),
        work: {
          kind: 'frontend',
          size: 'large',
          milestone: DRAG,
          areas: ['apps/desktop/src/features/dnd'],
        },
        escalation: { level: 2, rejections: 0, from: account(ids.work), at: ago(26) },
      }),
    }),
    job(integrationIds.locked, null, {
      title: '拖放時的預覽影像',
      state: 'queued',
      waiting: { reason: 'area_locked', jobs: [integrationIds.escalated] },
      createdAt: ago(4 * 60),
      updatedAt: ago(26),
      place: place('coding', DRAG, {
        placement: placed('coding', 'frontend', null, [], ago(4 * 60)),
        work: {
          kind: 'frontend',
          size: 'small',
          milestone: DRAG,
          areas: ['apps/desktop/src/features/dnd/preview'],
        },
      }),
    }),
    job(integrationIds.integrating, codex, {
      title: 'Integrate "多視窗的 IPC 通道"',
      state: 'working',
      priority: 'high',
      risk: 'low',
      step: 'Bash git merge --no-ff 746d77303263',
      changedFiles: 2,
      createdAt: ago(49),
      updatedAt: ago(0.5),
      runStartedAt: ago(48),
      place: {
        team: teamIds.app,
        role: 'research',
        goal: integrationIds.goal,
        progress: { done: 1, total: 3 },
        work: { kind: 'frontend', size: 'small' },
        placement: placed(
          'research',
          'frontend',
          codex,
          [{ type: 'continuity', job: integrationIds.conflicted }],
          ago(49),
        ),
        integrates: {
          job: integrationIds.conflicted,
          commit: commitOf('tmw02c'),
          cause: 'conflict',
          round: 1,
        },
      },
    }),
    job(integrationIds.reviewer, codex, {
      title: 'Review "視窗選單與快捷鍵"',
      state: 'working',
      risk: 'low',
      step: 'Bash git diff 9f3c..HEAD -- apps/desktop/src/menu',
      createdAt: ago(12),
      updatedAt: ago(0.3),
      runStartedAt: ago(11),
      place: {
        team: teamIds.app,
        role: 'research',
        goal: integrationIds.goal,
        work: { kind: 'review', size: 'small' },
        placement: placed(
          'research',
          'review',
          codex,
          [{ type: 'engine', engine: 'codex' }],
          ago(12),
          {
            step: 'named',
            isPinned: true,
          },
        ),
        reviews: { job: integrationIds.reviewed, round: 2 },
      },
    }),
    job(integrationIds.signed, account(ids.research), {
      title: '安裝程式改用新的簽章流程',
      state: 'done',
      summary: '簽章改在打包最後一步，憑證從鑰匙圈讀，不寫進記錄。',
      changedFiles: 3,
      conversation: '0192f7a0-0006-7000-8000-00000000a003',
      createdAt: ago(5 * 60),
      updatedAt: ago(3 * 60),
      runStartedAt: ago(5 * 60 - 1),
      runEndedAt: ago(3 * 60 + 5),
      place: {
        team: teamIds.app,
        role: 'operations',
        goal: goalIds.signing,
        progress: { done: 3, total: 3 },
        work: { kind: 'devops', size: 'medium' },
        placement: placed(
          'operations',
          'devops',
          account(ids.research),
          [{ type: 'onlyChoice' }],
          ago(5 * 60),
        ),
        merge: signedItem(now),
      },
    }),
    job(integrationIds.debugging, null, {
      title: 'Fix the final check "e2e"',
      state: 'queued',
      priority: 'high',
      risk: 'medium',
      waiting: { reason: 'workers_busy' },
      conversation: '0192f7a0-0006-7000-8000-00000000a003',
      createdAt: ago(2 * 60 + 50),
      updatedAt: ago(2 * 60 + 50),
      place: {
        team: teamIds.app,
        role: 'operations',
        goal: goalIds.signing,
        work: { kind: 'debugging', size: 'medium' },
        placement: placed('operations', 'debugging', null, [], ago(2 * 60 + 50)),
      },
    }),
  ];
}

/** The sample role tasks with their merges: 「0.1.47 打包」 is in its goal's branch. */
export function withMerge(job: TeamJob, now: number): TeamJob {
  if (job.id !== integrationIds.released || !job.place) return job;
  return { ...job, place: { ...job.place, merge: merged(job.id, now, 9 * 60 - 5) } };
}

/** The three goals' integration branches. */
