import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewGoal, TeamHandoverCause, TeamLeadChange } from '@/ipc/types';
import { switchedToast } from './switchedToast';

const t = i18n.getFixedT('zh-TW');
const now = Date.parse('2026-12-05T10:00:00Z');
const work = { worker: { account: 'a1' }, name: 'Work' };
const backup = { worker: { account: 'a2' }, name: '備援駕駛員' };

function goalWith(cause: TeamHandoverCause, at = now - 5_000): CrewGoal {
  const change: TeamLeadChange = {
    from: work,
    to: cause === 'nearly_full' ? backup : work,
    cause,
    at: new Date(at).toISOString(),
  };
  return { id: 'o1', title: '登入頁', leadChanges: [change] } as CrewGoal;
}

describe('a goal the daemon moved on by itself', () => {
  it('says who leads now when the lead’s usage nearly ran out', () => {
    const toast = switchedToast(goalWith('nearly_full'), new Set(), t, now);
    expect(toast).toEqual({
      title: '「登入頁」改由 備援駕駛員 擔任駕駛員',
      description: 'Work 的額度快用完了，在用完之前先換手。',
    });
  });

  it('says the conversation went on anew when its record grew large', () => {
    const toast = switchedToast(goalWith('record_too_large'), new Set(), t, now);
    expect(toast?.title).toBe('「登入頁」開了新對話接手');
    expect(toast?.description).toBe('舊對話的紀錄變大了，駕駛員改在新對話接著做；舊對話還保留著。');
  });

  it('says the conversation went on anew when its record was gone', () => {
    const toast = switchedToast(goalWith('record_missing'), new Set(), t, now);
    expect(toast).toEqual({
      title: '「登入頁」開了新對話接手',
      description: '之前的對話紀錄不在了，駕駛員帶著目標和未辦事項，在新對話接著做。',
    });
  });

  it('tells each change once, and only while it is news', () => {
    const told = new Set<string>();
    const goal = goalWith('nearly_full');
    expect(switchedToast(goal, told, t, now)).not.toBeNull();
    expect(switchedToast(goal, told, t, now)).toBeNull();
    expect(switchedToast(goalWith('nearly_full', now - 120_000), told, t, now)).toBeNull();
    expect(switchedToast(goalWith('weekly_limit'), told, t, now)).toBeNull();
  });
});
