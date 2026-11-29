import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { TeamJobState } from '@/ipc/types';
import type { TeamTool } from '../claudeChat/team/teamTools';

const STATES: readonly TeamJobState[] = [
  'starting',
  'working',
  'pausing',
  'paused',
  'done',
  'failed',
  'cancelled',
];
const STEPS: readonly (TeamTool | 'waitAll')[] = [
  'helpers',
  'delegate',
  'wait',
  'waitAll',
  'pause',
  'resume',
  'reply',
  'cancel',
];

describe('collaboration wording', () => {
  it.each(['zh-TW', 'en'] as const)('has every state and step in %s', (language) => {
    const keys = [
      ...STATES.map((state) => `team.state.${state}`),
      ...STEPS.flatMap((step) => [`team.step.live.${step}`, `team.step.done.${step}`]),
    ];
    for (const key of keys) {
      expect(i18n.exists(key, { lng: language, fallbackLng: false }), `${language} ${key}`).toBe(
        true,
      );
    }
  });

  it('counts changed files in each language', () => {
    expect(i18n.getFixedT('zh-TW')('team.card.changedFiles', { count: 3 })).toBe('變更了 3 個檔案');
    expect(i18n.getFixedT('en')('team.card.changedFiles', { count: 1 })).toBe('1 file changed');
    expect(i18n.getFixedT('en')('team.card.changedFiles', { count: 0 })).toBe('No files changed');
  });
});
