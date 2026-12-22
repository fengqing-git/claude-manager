import { afterAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewGoalWaiting, CrewGoalWaitReason, CrewGoalWaitWhy } from '@/ipc/types';
import { delayWords, goalWaitDetail, goalWaitWords } from './goalWords';

const t = i18n.t.bind(i18n);

const WHYS: Record<CrewGoalWaitWhy, CrewGoalWaitReason> = {
  trust_prompt: 'claude_not_ready',
  code_mode: 'claude_not_ready',
  timed_out: 'claude_not_ready',
  gone: 'unavailable',
  wider_folder: 'folder_not_shared',
  not_the_projects: 'folder_not_shared',
  not_shared: 'folder_not_shared',
  records_not_mounted: 'claude_not_ready',
  record_not_found: 'claude_not_ready',
  records_account_stopped: 'claude_not_ready',
};

function waiting(why?: CrewGoalWaitWhy): CrewGoalWaiting {
  return {
    reason: why ? WHYS[why] : 'unavailable',
    worker: { worker: { account: '1' }, name: 'Work' },
    detail: 'in plain English',
    ...(why ? { why } : {}),
  };
}

describe('what a goal’s wait comes to', () => {
  afterAll(() => i18n.changeLanguage('zh-TW'));

  it.each(['zh-TW', 'zh-CN', 'en', 'ja'])('is worded in %s', async (language) => {
    await i18n.changeLanguage(language);
    const said = (Object.keys(WHYS) as CrewGoalWaitWhy[]).map((why) =>
      goalWaitDetail(waiting(why), t),
    );
    for (const words of said) {
      expect(words).not.toContain('in plain English');
      expect(words).not.toMatch(/[{}]|goalWait/);
    }
    expect(new Set(said).size).toBe(said.length);
  });

  it('is what the programs said where that is all there is', () => {
    expect(goalWaitDetail(waiting(), t)).toBe('in plain English');
    expect(goalWaitDetail(undefined, t)).toBeUndefined();
  });
});

describe('a goal handed over ahead of its lead’s limit', () => {
  afterAll(() => i18n.changeLanguage('zh-TW'));

  it.each([
    ['zh-TW', 'Work 額度快用完，正在換 Personal 接手…'],
    ['zh-CN', 'Work 额度快用完，正在换 Personal 接手…'],
    ['en', 'Work had nearly used up its usage; Personal is taking over…'],
    ['ja', 'Work が利用枠をほぼ使い切ったため、Personal に引き継いでいます…'],
  ])('says why in %s', async (language, said) => {
    await i18n.changeLanguage(language);
    const delay = {
      reason: 'handover' as const,
      since: '2026-12-05T10:00:00Z',
      worker: { worker: { account: '1' }, name: 'Work' },
      cause: 'nearly_full' as const,
    };
    const lead = { worker: { account: '2' }, name: 'Personal' };
    expect(delayWords({ delay, lead }, t)).toBe(said);
  });
});

describe('a goal whose conversation has no record any more', () => {
  const work = { worker: { account: '1' }, name: 'Work' };
  const delay = {
    reason: 'handover' as const,
    since: '2026-12-05T10:00:00Z',
    worker: work,
    cause: 'record_missing' as const,
  };

  it('says its lead goes on in a new one, or who takes over', () => {
    expect(delayWords({ delay, lead: work }, t)).toBe('正在開新對話接手…');
    const lead = { worker: { account: '2' }, name: 'Personal' };
    expect(delayWords({ delay, lead }, t)).toBe('Work 對話紀錄不在了，正在換 Personal 接手…');
  });
});

describe('a goal that waits while all work is paused', () => {
  it('names the plugin that paused it, else says only that all is paused', () => {
    const paused: CrewGoalWaiting = { reason: 'paused' };
    const clock = () => '14:30';
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    expect(goalWaitWords(paused, clock, t)).toBe('全部暫停中');
    expect(goalWaitWords(paused, clock, t, plugin)).toBe('插件「Tidy」暫停了全部工作');
  });
});
