import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { TeamJob, TeamWorkerRest, TeamWorkerView } from '@/ipc/types';
import { seatLine } from './seatWords';

const NOW = Date.parse('2026-11-27T10:00:00');

function line(patch: Partial<Parameters<typeof seatLine>[0]>) {
  return seatLine({
    t: i18n.t,
    state: 'idle',
    view: undefined,
    isLead: false,
    isAgent: false,
    hosting: 0,
    jobs: [],
    now: NOW,
    locale: 'zh-TW',
    ...patch,
  });
}

describe('a member card’s second line', () => {
  it('says until when it rests in a few words, and keeps the reason for its name', () => {
    const rest: TeamWorkerRest = {
      helper: 'w',
      name: 'Work',
      reason: 'quota',
      window: 'weekly',
      until: new Date(NOW + 2 * 86_400_000).toISOString(),
    };
    const said = line({ state: 'resting', rest });
    expect(said.text).toMatch(/^休息到 週.+:\d\d$/);
    expect(said.full).toMatch(/^本週額度用完，週.+ 恢復$/);
    expect(said.tone).toBe('rest');
  });

  it('names what holds a rest that has no end time', () => {
    const rest: TeamWorkerRest = { helper: 'w', name: 'Work', reason: 'sign_in_ended' };
    expect(line({ state: 'problem', rest })).toMatchObject({ text: '登入失效', tone: 'danger' });
  });

  it('shortens a usage limit from the member view the same way', () => {
    const view = {
      state: 'five_hour_limit',
      until: new Date(NOW + 3_600_000).toISOString(),
    } as TeamWorkerView;
    const said = line({ state: 'resting', view });
    expect(said.text).toMatch(/^休息到 \d\d:\d\d$/);
    expect(said.full).toMatch(/^5 小時額度 · \d\d:\d\d 恢復$/);
  });

  it('keeps the count of further tasks apart, so a long title never hides it', () => {
    const jobs = [{ title: '依角色派工與換人續接' }, { title: '另一件' }] as TeamJob[];
    const said = line({ state: 'working', jobs });
    expect(said).toMatchObject({ text: '依角色派工與換人續接', extra: '+1' });
    expect(said.full).toBe('依角色派工與換人續接 等 2 個');
  });

  it('says an agent busy elsewhere without the place, which its name still carries', () => {
    const said = line({ isAgent: true, view: { state: 'working' } as TeamWorkerView });
    expect(said.text).toBe('在別處工作');
    expect(said.full).toBe('這台 Mac · 在其他地方工作');
  });
});
