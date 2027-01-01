// What a Google account has used of its Antigravity in the preview.
import type { ProviderQuota, ProviderQuotaGroup } from '../../types';
import { MOCK_AGY, MOCK_AGY_STARTER } from './cases';

/** As `plan` has it, last read just now: how many groups and windows there are is the plan's. */
export function agyQuotaAt(now: number, plan = 'Google AI Pro'): ProviderQuota {
  const at = (hours: number) => new Date(now + hours * 3_600_000).toISOString();
  const weekly = (percent: number): ProviderQuotaGroup['windows'][number] => ({
    kind: 'weekly',
    percent,
    minutes: 10_080,
    resetsAt: at(76),
  });
  const starter: ProviderQuotaGroup[] = [{ id: 'gemini', windows: [weekly(39)], isReached: false }];
  const paid: ProviderQuotaGroup[] = [
    {
      id: 'gemini',
      windows: [{ kind: 'fiveHour', percent: 34, minutes: 300, resetsAt: at(3) }, weekly(61)],
      isReached: false,
    },
    {
      id: 'other',
      windows: [{ kind: 'fiveHour', percent: 100, minutes: 300, resetsAt: at(1.5) }, weekly(82)],
      isReached: true,
    },
  ];
  return {
    provider: MOCK_AGY,
    plan,
    readAt: new Date(now - 60_000).toISOString(),
    groups: plan === MOCK_AGY_STARTER ? starter : paid,
  };
}
