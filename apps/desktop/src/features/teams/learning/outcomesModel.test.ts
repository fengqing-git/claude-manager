import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { TeamOutcomeStat } from '@/ipc/types';
import { formatDuration } from '@/lib/format';
import type { Format } from '@/lib/useFormat';
import { memberOutcomes, outcomeFacts, outcomeNote, roundsWord } from './outcomesModel';

const t = i18n.t;
const format = {
  locale: 'zh-TW',
  duration: (milliseconds: number) => formatDuration(milliseconds, t),
} as Format;

const stat = (patch: Partial<TeamOutcomeStat>): TeamOutcomeStat => ({
  worker: { agent: 'a1cx' },
  class: 'codex',
  kind: 'algorithm',
  tasks: 7,
  firstPassPercent: 85,
  roundsTenths: 11,
  averageMinutes: 24,
  capability: 919,
  isStrong: true,
  isCapable: true,
  updatedAt: '2026-11-28T09:00:00Z',
  ...patch,
});

describe('a member’s record', () => {
  it('keeps its own kinds by class, the class it ran most first', () => {
    const research = { account: '0192f7a0-0000-7000-8000-000000000004' };
    const groups = memberOutcomes(
      [
        stat({}),
        stat({ worker: research, class: 'claude_sonnet', kind: 'docs', tasks: 3 }),
        stat({ worker: research, class: 'claude_opus', kind: 'backend', tasks: 5 }),
        stat({ worker: research, class: 'claude_opus', kind: 'debugging', tasks: 2 }),
      ],
      research,
    );
    expect(groups.map((group) => [group.class, group.stats.map((one) => one.kind)])).toEqual([
      ['claude_opus', ['backend', 'debugging']],
      ['claude_sonnet', ['docs']],
    ]);
    expect(memberOutcomes(null, research)).toEqual([]);
  });

  it('puts what counts first, then by how many tasks, then in the app’s order of kinds', () => {
    const [group] = memberOutcomes(
      [
        stat({ kind: 'debugging', tasks: 2, capability: undefined }),
        stat({ kind: 'systems', tasks: 4 }),
        stat({ kind: 'performance', tasks: 4 }),
        stat({ kind: 'algorithm', tasks: 7 }),
      ],
      { agent: 'a1cx' },
    );
    expect(group?.stats.map((one) => one.kind)).toEqual([
      'algorithm',
      'performance',
      'systems',
      'debugging',
    ]);
  });

  it('says when its record makes it able, and when it is too short to count', () => {
    expect(outcomeNote(stat({}))).toBeNull();
    expect(
      outcomeNote(stat({ class: 'gemini', kind: 'testing', isStrong: undefined, capability: 662 })),
    ).toBe('capableByRecord');
    expect(outcomeNote(stat({ capability: undefined, isCapable: undefined }))).toBe('tooFew');
    // Counted but not good enough: nothing to say beyond its numbers.
    expect(
      outcomeNote(stat({ isStrong: undefined, isCapable: undefined, capability: 436 })),
    ).toBeNull();
    expect(t('teamsLearning.outcomes.tooFew')).toBe('還不到 3 個任務，先不算');
  });

  it('says its first-time rate, rounds and time the way people read them', () => {
    expect(outcomeFacts(stat({}), t, format)).toEqual([
      '一次通過 85%',
      '平均 1.1 輪',
      '每個約 24 分鐘',
    ]);
    expect(outcomeFacts(stat({ roundsTenths: 10, averageMinutes: 75 }), t, format)).toEqual([
      '一次通過 85%',
      '平均 1 輪',
      '每個約 1 小時 15 分',
    ]);
    // Before one was accepted there is no time to say.
    expect(outcomeFacts(stat({ averageMinutes: undefined }), t, format)).toHaveLength(2);
    expect(roundsWord(13, 'en')).toBe('1.3');
    expect(roundsWord(-4, 'en')).toBe('0');
  });
});
