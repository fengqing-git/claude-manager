import { afterAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewGoalWaiting, CrewGoalWaitReason, CrewGoalWaitWhy } from '@/ipc/types';
import { goalWaitDetail } from './goalWords';

const t = i18n.t.bind(i18n);

const WHYS: Record<CrewGoalWaitWhy, CrewGoalWaitReason> = {
  trust_prompt: 'claude_not_ready',
  code_mode: 'claude_not_ready',
  timed_out: 'claude_not_ready',
  gone: 'unavailable',
  wider_folder: 'folder_not_shared',
  not_the_projects: 'folder_not_shared',
  not_shared: 'folder_not_shared',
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
