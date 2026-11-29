import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { Team, TeamPlacement, TeamSuggestion } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { cardStanding } from '../model/standing';
import { isOnOpenCard, isOnSetAsideCard } from './cards';
import { actionWords, decidedLine, suggestionBody, suggestionTitle } from './suggestionWords';
import {
  areaHolders,
  dispatchWait,
  placementBadges,
  quotaWords,
  reasonSentence,
  reroutedWords,
  roleWord,
} from './words';

const t = i18n.t;
const team = sampleTeams(Date.parse('2026-11-27T10:00:00Z')).find(
  (one) => one.id === teamIds.app,
) as Team;
const codex = { worker: { agent: 'a1cx' }, name: 'Codex' };
const at = '2026-11-27T10:00:00Z';
const clock = (time: string) => time.slice(11, 16);
const sampleJob = {
  id: 't1',
  leader: ids.personal,
  number: 0,
  priority: 'normal' as const,
  rank: 0,
  folder: '/tmp',
  helperName: '',
  title: '一件事',
  state: 'queued' as const,
  branch: '',
  worktree: '',
  createdAt: at,
  updatedAt: at,
};

describe('派工理由', () => {
  it('says the kind, the member and why, as the owner wrote it', () => {
    const placement: TeamPlacement = {
      step: 'role',
      role: 'coding',
      kind: 'algorithm',
      worker: codex,
      factors: [
        { type: 'strength', kind: 'algorithm' },
        { type: 'headroom', percent: 70, isEstimate: false },
      ],
      at,
    };
    expect(reasonSentence(placement, team, t)).toBe('演算法 · Codex 擅長，額度剩 70%');
  });

  it('names an estimate, another kind, and an engine its name does not already say', () => {
    const placement: TeamPlacement = {
      step: 'borrowed',
      role: 'research',
      kind: 'algorithm',
      worker: codex,
      factors: [
        { type: 'engine', engine: 'codex' },
        { type: 'strength', kind: 'performance' },
        { type: 'headroom', percent: 65, isEstimate: true },
        { type: 'cost', tier: 'low', preference: 'saving' },
        { type: 'lightLoad' },
      ],
      at,
    };
    expect(reasonSentence(placement, team, t)).toBe(
      '演算法 · Codex 任務指定，擅長效能，額度約剩 65%，最省錢',
    );
    const work = { worker: { account: ids.work }, name: 'Work' };
    expect(
      reasonSentence(
        { ...placement, worker: work, factors: [{ type: 'engine', engine: 'claude' }] },
        team,
        t,
      ),
    ).toBe('演算法 · Work 任務指定 Claude');
  });

  it('uses the role’s name without a kind, and says when nobody has it yet', () => {
    expect(reasonSentence({ step: 'named', role: 'research', at }, team, t)).toBe(
      '調研 · 等待安排',
    );
    expect(
      reasonSentence({ step: 'needs_owner', role: 'r7sec1', suggestion: 's7sec1', at }, team, t),
    ).toBe('資安審查 · 等你決定');
    expect(reasonSentence(undefined, team, t)).toBeNull();
  });

  it('marks what is out of the ordinary', () => {
    const marks = (placement: TeamPlacement) =>
      placementBadges(placement, team, t).map((badge) => badge.kind);
    expect(marks({ step: 'role', at })).toEqual([]);
    expect(marks({ step: 'related_role', at })).toEqual(['related']);
    expect(marks({ step: 'owner', worker: codex, isPinned: true, at })).toEqual([
      'owner',
      'pinned',
    ]);
    expect(placementBadges({ step: 'borrowed', role: 'research', at }, team, t)).toEqual([
      { kind: 'borrowed', from: '調研' },
    ]);
  });
});

describe('what a task waits for', () => {
  const queued = (waiting: NonNullable<Parameters<typeof dispatchWait>[0]['waiting']>) =>
    dispatchWait({ state: 'queued', waiting }, t, clock);

  it('says when a role with nobody able moves it, or that the team is at its cap', () => {
    expect(queued({ reason: 'role_empty', until: '2026-11-27T10:42:00Z' })).toBe(
      '角色裡沒有能接它的成員，10:42 改派',
    );
    expect(queued({ reason: 'role_empty' })).toBe('角色裡沒有能接它的成員，稍後改派');
    expect(queued({ reason: 'team_full' })).toBe('團隊已達同時進行的上限');
    expect(dispatchWait({ state: 'working', waiting: { reason: 'team_full' } }, t, clock)).toBe(
      null,
    );
  });

  it('names the member it waits for, and by when anyone free takes it', () => {
    expect(queued({ reason: 'workers_busy' })).toBeNull();
    expect(queued({ reason: 'workers_busy', worker: codex })).toBe('等 Codex 空出名額');
    expect(queued({ reason: 'workers_busy', worker: codex, until: '2026-11-27T10:42:00Z' })).toBe(
      '等 Codex 空出名額，最晚 10:42 交給有空的成員',
    );
  });

  it('asks the person only while its card is open', () => {
    const onCard = {
      state: 'queued' as const,
      waiting: { reason: 'needs_owner' as const },
      place: { team: team.id, placement: { step: 'needs_owner' as const, suggestion: 's1', at } },
    };
    // Cards not known yet: taken at its word.
    expect(dispatchWait(onCard, t, clock)).toBe('等你處理建議卡');
    expect(isOnOpenCard(onCard, undefined)).toBe(true);
    expect(dispatchWait(onCard, t, clock, new Set(['s1']))).toBe('等你處理建議卡');
    expect(dispatchWait(onCard, t, clock, new Set())).toBe('你先前沒有採用，任務繼續等');
    expect(isOnSetAsideCard(onCard, new Set())).toBe(true);
    expect(cardStanding({ ...sampleJob, ...onCard }, new Set())).toBe('queued');
    expect(cardStanding({ ...sampleJob, ...onCard }, new Set(['s1']))).toBe('decide');
  });
});

describe('a task held by an area lock', () => {
  const titles = new Map([
    ['ta', '畫面傳輸改用無鎖環形佇列'],
    ['tb', '比較 GPU 解碼耗時'],
  ]);
  const titleOf = (id: string) => titles.get(id);
  const held = (jobs: string[] | undefined, state: 'queued' | 'working' = 'queued') =>
    dispatchWait(
      { state, waiting: { reason: 'area_locked', ...(jobs ? { jobs } : {}) } },
      t,
      clock,
      undefined,
      titleOf,
    );

  it('names the one task it waits for by its title', () => {
    expect(held(['ta'])).toBe('等「畫面傳輸改用無鎖環形佇列」合併：改到同樣的資料夾');
    expect(held(['ta'], 'working')).toBeNull();
  });

  it('names the first it can of several, and says how many hold it', () => {
    expect(held(['tgone', 'tb', 'ta'])).toBe(
      '等「比較 GPU 解碼耗時」等 3 個任務合併：改到同樣的資料夾',
    );
    expect(areaHolders({ jobs: ['tgone', 'tb', 'ta'] }, titleOf)).toEqual({
      named: { job: 'tb', title: '比較 GPU 解碼耗時' },
      count: 3,
    });
    const en = i18n.getFixedT('en');
    expect(
      dispatchWait(
        { state: 'queued', waiting: { reason: 'area_locked', jobs: ['ta', 'tb'] } },
        en,
        clock,
        undefined,
        titleOf,
      ),
    ).toBe(
      'Waiting for “畫面傳輸改用無鎖環形佇列” and 1 more to merge: it changes the same folders',
    );
  });

  it('never shows an id when no title is known', () => {
    expect(held(['tgone'])).toBe('等另一個任務合併：改到同樣的資料夾');
    expect(held(undefined)).toBe('等另一個任務合併：改到同樣的資料夾');
    expect(held(['tgone', 'tlost'])).toBe('等 2 個任務合併：改到同樣的資料夾');
    expect(
      dispatchWait({ state: 'queued', waiting: { reason: 'area_locked', jobs: ['ta'] } }, t, clock),
    ).toBe('等另一個任務合併：改到同樣的資料夾');
  });
});

describe('roles and moves in words', () => {
  it('never shows a role’s id: a preset by its name, a gone role as deleted', () => {
    expect(roleWord(team, 'coding', t)).toBe('程式設計');
    expect(roleWord({ roles: [] }, 'code_review', t)).toBe('程式碼審查');
    expect(roleWord(team, 'r9gone', t)).toBe('已刪除的角色');
  });

  it('says a task routed again moved only when its role changed', () => {
    const line = (from: string | undefined, role: string) =>
      reroutedWords(
        { role, what: { kind: 'rerouted', ...(from ? { from } : {}), step: 'role' } },
        team,
        t,
      );
    expect(line(undefined, 'coding')).toBe('已排入程式設計');
    expect(line('coding', 'coding')).toBe('已排入程式設計');
    expect(line('research', 'coding')).toBe('從調研改派到程式設計');
  });
});

describe('an agent’s usage left', () => {
  it('says how often it hit a limit lately, and nothing over an account’s reading', () => {
    expect(
      quotaWords({ leftPercent: 60, basis: 'recent_limits', limitsThisWeek: 2 }, true, t),
    ).toBe('最近 7 天碰到 2 次上限，估計剩 60%');
    expect(quotaWords({ leftPercent: 80, basis: 'unknown', limitsThisWeek: 0 }, true, t)).toBe(
      '最近 7 天沒碰過上限，估計剩 80%',
    );
    expect(quotaWords({ leftPercent: 52, basis: 'reading', limitsThisWeek: 0 }, false, t)).toBe(
      null,
    );
    expect(quotaWords(undefined, true, t)).toBeNull();
  });
});

describe('a suggestion card', () => {
  const card = (action: TeamSuggestion['action'], patch: Partial<TeamSuggestion> = {}) => ({
    kind: 'algorithm' as const,
    action,
    state: 'open' as const,
    ...patch,
  });
  const personal = { worker: { account: ids.personal }, name: 'Personal' };

  it('says what nobody could take and what one press does', () => {
    const add = card({ type: 'addMember', role: 'coding', worker: personal });
    expect(suggestionTitle(add, team, t)).toBe('沒有人能接「演算法」的工作');
    expect(suggestionBody(add, team, t)).toBe('把 Personal 加進「程式設計」，這些任務就能開始。');
    const named = card(
      { type: 'addMember', role: 'r7sec1', worker: personal },
      { kind: undefined },
    );
    expect(suggestionTitle(named, team, t)).toBe('「資安審查」沒有人能接這些任務');
    expect(suggestionBody(card({ type: 'addRole', preset: 'docs' }), team, t)).toBe(
      '團隊少了「文件撰寫」這個角色，加回來就能接這些任務。',
    );
    expect(suggestionBody(card({ type: 'addKind', role: 'coding', kind: 'docs' }), team, t)).toBe(
      '讓「程式設計」也負責文件，由它的成員來做。',
    );
    expect(actionWords(card({ type: 'allowBorrowing' }), team, t)).toBe('允許借調');
  });

  it('folds into one quiet line once decided', () => {
    const add = { type: 'addMember' as const, role: 'coding', worker: personal };
    expect(decidedLine(card(add, { state: 'applied' }), team, t)).toBe(
      '已採用：把 Personal 加進「程式設計」',
    );
    expect(decidedLine(card(add, { state: 'dismissed' }), team, t)).toBe(
      '先不要：把 Personal 加進「程式設計」，任務繼續等',
    );
    expect(decidedLine(card(add, { state: 'obsolete' }), team, t)).toBe('這張建議已不需要');
    expect(decidedLine(card({ type: 'openLineup' }, { state: 'applied' }), team, t)).toBe(
      '已到陣容處理',
    );
  });
});
