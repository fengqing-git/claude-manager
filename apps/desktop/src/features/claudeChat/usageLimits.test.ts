import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { limitReached, resetCountdown, usageAtLimit } from './usageLimits';

const NOW = new Date('2026-11-04T12:00:00Z').getTime();
const t = i18n.t.bind(i18n);

describe('usage limits', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('counts a limit as reached only until its reset', () => {
    const limit = { kind: 'five_hour', percentUsed: 100, resetsAt: '2026-11-04T13:00:00Z' };
    expect(limitReached(limit, NOW)).toBe(true);
    expect(limitReached({ ...limit, resetsAt: '2026-11-04T11:00:00Z' }, NOW)).toBe(false);
    expect(limitReached({ ...limit, percentUsed: 99 }, NOW)).toBe(false);
    expect(usageAtLimit(null, NOW)).toBe(false);
  });

  it('counts down in the largest units that fit', () => {
    expect(resetCountdown('2026-11-06T13:30:00Z', NOW, t)).toBe('還有 2 天 1 小時');
    expect(resetCountdown('2026-11-04T15:12:00Z', NOW, t)).toBe('還有 3 小時 12 分');
    expect(resetCountdown('2026-11-04T12:42:00Z', NOW, t)).toBe('還有 42 分鐘');
    expect(resetCountdown('2026-11-04T11:00:00Z', NOW, t)).toBeNull();
    expect(resetCountdown('not a date', NOW, t)).toBeNull();
  });
});
