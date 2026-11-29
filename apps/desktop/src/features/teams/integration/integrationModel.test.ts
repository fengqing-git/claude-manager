import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { apiError, DaemonError } from '@/ipc/errors';
import { sampleIntegrations } from '@/ipc/mock/teams/integrationRecords';
import { integrationIds, sampleIntegrationJobs } from '@/ipc/mock/teams/integrationSamples';
import { goalIds } from '@/ipc/mock/teams/samples';
import type { TeamIntegration, TeamJob } from '@/ipc/types';
import { escalationWords } from './FlowBlock';
import { flowMarks } from './flowModel';
import {
  asksBeforeLanding,
  canLand,
  fixTaskOf,
  fixTitleOf,
  goalIntegrations,
  integrationStatus,
  landRefusalOf,
  mergeProgress,
  pathsOf,
  statusTone,
} from './integrationModel';
import { landRefusalWords, mergeMarkWord, problemWords, statusWords } from './integrationWords';
import { retryRefusal } from './RetryMerge';

const t = i18n.t;
const now = Date.parse('2026-11-28T10:00:00Z');
const jobs = sampleIntegrationJobs(now);
const branches = sampleIntegrations(now);
const branchOf = (goal: string) => branches.find((one) => one.goal === goal) as TeamIntegration;
const titleOf = (id: string) => jobs.find((job) => job.id === id)?.title;
const checkName = (id: string) => (id === 'e2e' ? '端對端測試' : id);
const words = (integration: TeamIntegration, list: readonly TeamJob[] = jobs) =>
  statusWords(integrationStatus(integration, list), integration, titleOf, checkName, t);

describe('a goal’s integration branches', () => {
  it('are its own, in a steady order, and none from an older daemon', () => {
    expect(goalIntegrations(branches, integrationIds.goal).map((one) => one.goal)).toEqual([
      integrationIds.goal,
    ]);
    expect(goalIntegrations(null, integrationIds.goal)).toEqual([]);
  });

  it('count what is merged of what the goal will bring in, leaving its own tasks out', () => {
    // Merged: 視窗狀態; queued: the IPC channel; under way: menu, drag, preview. The integration
    // and review tasks never go into the queue themselves.
    expect(mergeProgress(branchOf(integrationIds.goal), jobs)).toEqual({ merged: 1, total: 5 });
    expect(mergeProgress(branchOf(goalIds.signing), jobs)).toEqual({ merged: 1, total: 2 });
  });

  it('say what the branch does in a phrase, naming tasks by their titles', () => {
    expect(words(branchOf(integrationIds.goal))).toBe(
      '「多視窗的 IPC 通道」合併時衝突，等「Integrate "多視窗的 IPC 通道"」解決',
    );
    expect(words(branchOf(goalIds.release))).toBe('總驗收通過，可以合到 main');
    expect(words(branchOf(goalIds.signing))).toBe(
      '總驗收沒過：端對端測試，已派出「Fix the final check "e2e"」',
    );
    const merging: TeamIntegration = {
      ...branchOf(integrationIds.goal),
      state: 'merging',
      items: [{ ...branchOf(integrationIds.goal).items[1], state: 'merging' } as never],
    };
    expect(words(merging)).toBe('正在合併「多視窗的 IPC 通道」');
    expect(words({ ...merging, items: [] })).toBe('正在帶進 main 的新提交');
    expect(words({ ...merging, state: 'checking', items: [] })).toBe('正在跑總驗收');
    expect(words({ ...branchOf(goalIds.release), state: 'idle' })).toBe(
      '驗收過的都合進來了，等其他任務完成',
    );
    expect(words({ ...branchOf(goalIds.release), state: 'idle', items: [] })).toBe(
      '還沒有任務合進來',
    );
  });

  it('say a stopped merge nobody took yet, and a failed final check without its task', () => {
    const stopped = branchOf(integrationIds.goal);
    const untaken: TeamIntegration = {
      ...stopped,
      items: stopped.items.map(({ integrationJob: _, ...item }) =>
        item.state === 'conflict' ? { ...item, state: 'check_failed' as const } : item,
      ),
    };
    expect(words(untaken)).toBe('「多視窗的 IPC 通道」合併後驗收沒過，還沒有人接手');
    expect(words(branchOf(goalIds.signing), [])).toBe('總驗收沒過：端對端測試');
  });

  it('say a landing, and whether it only moved the branch forward', () => {
    const landed: TeamIntegration = {
      ...branchOf(goalIds.release),
      state: 'landed',
      landed: { into: 'main', commit: 'abc', isFastForward: true, at: '2026-11-28T09:00:00Z' },
    };
    expect(words(landed)).toBe('已合到 main（快轉）');
    expect(statusTone(integrationStatus(landed, jobs))).toBe('ok');
  });

  it('offer landing when something is in and not landed, asking first before the checks pass', () => {
    const passed = branchOf(goalIds.release);
    expect(canLand(passed)).toBe(true);
    expect(asksBeforeLanding(passed)).toBe(false);
    expect(canLand(branchOf(integrationIds.goal))).toBe(true);
    expect(asksBeforeLanding(branchOf(integrationIds.goal))).toBe(true);
    expect(canLand({ ...passed, state: 'checking' })).toBe(false);
    expect(canLand({ ...passed, workBranch: undefined })).toBe(false);
    expect(canLand({ ...passed, items: [] })).toBe(false);
    expect(
      canLand({ ...passed, landed: { into: 'main', commit: passed.head ?? '', at: 'x' } }),
    ).toBe(false);
    // A landing that made a merge commit moved the head past what it records as landed.
    const merged = {
      ...passed,
      state: 'landed' as const,
      head: 'f00dfeedf00dfeedf00dfeedf00dfeedf00dfeed',
      landed: { into: 'main', commit: passed.head ?? '', at: 'x' },
    };
    expect(canLand(merged)).toBe(false);
    // A later merge moves the branch on: there is something new to land.
    expect(canLand({ ...merged, state: 'idle' })).toBe(true);
  });

  it('name the fix of a failed final check by the check itself, else by title in its folder', () => {
    const failed = branchOf(goalIds.signing);
    expect(fixTaskOf(failed, jobs)?.id).toBe(integrationIds.debugging);
    const named = { ...failed, lastCheck: { ...failed.lastCheck, job: integrationIds.stored } };
    expect(fixTaskOf(named as TeamIntegration, jobs)?.id).toBe(integrationIds.stored);
    // A task of the goal in another repository is not this branch's fix.
    const elsewhere = jobs.map((job) =>
      job.id === integrationIds.debugging ? { ...job, folder: '/elsewhere' } : job,
    );
    expect(fixTaskOf(failed, elsewhere)).toBeUndefined();
    expect(fixTitleOf('Fix the final check "e2e"')).toEqual({ check: 'e2e', platform: null });
    expect(fixTitleOf('Fix the final check "unit" on mac')).toEqual({
      check: 'unit',
      platform: 'mac',
    });
    expect(fixTitleOf('Fix the final checks on linux')).toEqual({
      check: null,
      platform: 'linux',
    });
    expect(fixTitleOf('Fix the login page')).toBeNull();
  });
});

describe('what stops a branch', () => {
  it('says what is wrong and what to do', () => {
    const branch = branchOf(integrationIds.goal);
    expect(problemWords('no_git_account', branch, t)).toEqual({
      title: '團隊裡沒有帳號能修改這個資料夾',
      fix: '到陣容加入一個共享了這個資料夾的帳號，合併就會繼續。',
    });
    expect(problemWords('sync_conflict', branch, t).title).toBe('main 的新提交和整合分支衝突');
  });
});

describe('a refused landing', () => {
  const passed = branchOf(goalIds.release);
  const refused = (params: Record<string, string>) =>
    landRefusalWords(
      landRefusalOf({ code: 'invalid_request', message: 'refused', params }),
      passed,
      t,
    );

  it('says why in plain words, with what to do', () => {
    expect(refused({ reason: 'dirty', files: 'a.ts\nb.ts\nc.ts' })).toBe(
      '資料夾有 3 個檔案還沒提交，先提交或收起來再合併。',
    );
    expect(refused({ reason: 'branch_changed', branch: 'feature/x' })).toBe(
      '資料夾現在在 feature/x，切回 main 再合併。',
    );
    expect(refused({ reason: 'branch_changed', branch: '' })).toBe(
      '資料夾現在不在任何分支上，切回 main 再合併。',
    );
    expect(refused({ reason: 'conflict', files: '["Cargo.lock"]' })).toBe(
      '整合分支和 main 有 1 個檔案衝突，資料夾沒有動。請監工派一個任務把 main 合進整合分支後再試。',
    );
    expect(refused({ reason: 'nothing_to_land' })).toBe(
      'main 已經有整合分支的全部內容，不用再合併。',
    );
    expect(refused({ reason: 'busy' })).toBe('整合分支正在合併或驗收，等它完成再合併。');
  });

  it('counts the files the daemon counted beyond those it listed', () => {
    const refusal = landRefusalOf({
      code: 'invalid_request',
      message: 'dirty',
      params: { reason: 'dirty', files: 'a.ts', count: '12' },
    });
    expect(refusal).toMatchObject({ files: ['a.ts'], count: 12 });
  });

  it('is not one the page words when the daemon gave another reason or code', () => {
    expect(
      landRefusalOf({ code: 'invalid_request', message: 'x', params: { field: 'goal' } }),
    ).toBe(null);
    expect(landRefusalOf({ code: 'not_found', message: 'x' })).toBe(null);
    expect(landRefusalWords(null, passed, t)).toBe('這次沒有合併，資料夾沒有動。');
  });

  it('reads paths one per line or as a list', () => {
    expect(pathsOf(' a.ts \n\nb.ts\r\n')).toEqual(['a.ts', 'b.ts']);
    expect(pathsOf('["a.ts", 3, "b.ts"]')).toEqual(['a.ts', 'b.ts']);
    expect(pathsOf(undefined)).toEqual([]);
  });
});

describe('a task’s marks', () => {
  const byId = (id: string) => jobs.find((job) => job.id === id) as TeamJob;

  it('name what Claude Manager’s own task resolves, its merge, its review and escalation', () => {
    expect(flowMarks(byId(integrationIds.integrating))).toEqual([
      { kind: 'integrates', job: integrationIds.conflicted, round: 1 },
    ]);
    expect(flowMarks(byId(integrationIds.reviewer))).toEqual([
      { kind: 'reviews', job: integrationIds.reviewed, round: 2 },
    ]);
    // Accepted: the merge says where it stands; its review is behind it.
    expect(flowMarks(byId(integrationIds.conflicted)).map((mark) => mark.kind)).toEqual(['merge']);
    expect(flowMarks(byId(integrationIds.reviewed))).toEqual([
      { kind: 'review', round: 2, verdict: null, isOpen: true },
    ]);
    expect(flowMarks(byId(integrationIds.escalated))).toEqual([{ kind: 'escalation', level: 2 }]);
    expect(flowMarks(byId(integrationIds.locked))).toEqual([]);
  });

  it('say nothing of a review that ended without a verdict', () => {
    const reviewed = byId(integrationIds.reviewed);
    const place = reviewed.place as NonNullable<TeamJob['place']>;
    const unsaid = {
      ...reviewed,
      place: { ...place, review: { ...place.review, job: undefined } },
    };
    expect(flowMarks(unsaid as TeamJob)).toEqual([]);
    const passed = {
      ...reviewed,
      place: { ...place, review: { ...place.review, job: undefined, verdict: 'pass' } },
    };
    expect(flowMarks(passed as TeamJob)).toEqual([
      { kind: 'review', round: 2, verdict: 'pass', isOpen: false },
    ]);
  });

  it('word an escalation by who it moved from and who has it now', () => {
    const escalated = byId(integrationIds.escalated);
    expect(escalationWords(escalated, t)).toBe('第 2 級：Work 被退回兩次，改由 Research 接手');
    const place = escalated.place as NonNullable<TeamJob['place']>;
    const escalation = place.escalation as NonNullable<typeof place.escalation>;
    // Until the next member starts, the task still carries the old one.
    const waiting = {
      ...escalated,
      helper:
        escalation.from && 'account' in escalation.from.worker
          ? escalation.from.worker.account
          : undefined,
      helperName: 'Work',
    };
    expect(escalationWords(waiting, t)).toBe('第 2 級：Work 被退回兩次，改由另一位成員接手');
    const alone = {
      ...escalated,
      place: { ...place, escalation: { ...escalation, from: undefined } },
    };
    expect(escalationWords(alone, t)).toBe('第 2 級：改由另一位成員接手');
    const third = { ...escalated, place: { ...place, escalation: { ...escalation, level: 3 } } };
    expect(escalationWords(third, t)).toBe(
      '升級後仍沒能通過驗收。監工會重新拆解或改寫，仍不行時會問你。',
    );
  });

  it('tell a busy branch and a merge that has not stopped from other refusals', () => {
    const refused = (reason: string) =>
      retryRefusal(new DaemonError(apiError('invalid_request', 'refused', { reason })));
    expect(refused('busy')).toBe('busy');
    expect(refused('not_retryable')).toBe('notRetryable');
    expect(refused('other')).toBeNull();
    expect(t('teamsIntegration.retry.busy')).toBe('正在合併或驗收，稍後再試。');
  });

  it('word each merge state', () => {
    expect(mergeMarkWord({ state: 'conflict', conflictFiles: ['a', 'b'] }, t)).toBe(
      '衝突 2 個檔案',
    );
    expect(mergeMarkWord({ state: 'conflict' }, t)).toBe('合併衝突');
    expect(mergeMarkWord({ state: 'check_failed' }, t)).toBe('合併後驗收沒過');
    expect(mergeMarkWord({ state: 'merged' }, t)).toBe('已合併');
  });
});
