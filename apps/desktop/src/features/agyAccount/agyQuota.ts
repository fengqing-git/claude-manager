// What Antigravity's limits are, for each group of models that shares its own.
import type { TFunction } from 'i18next';
import { barOf, type QuotaBar } from '@/features/quota/quotaBars';
import type { InstanceQuota, ProviderQuota, ProviderQuotaWindow } from '@/ipc/types';
import { AGY } from './agyModel';

const DAY_MINUTES = 1440;

export interface AgyQuotaGroup {
  id: string;
  /** The words Google has for it, where the group is none this app names. */
  name: string | null;
  bars: QuotaBar[];
  /** Used up, though none of its windows says so. */
  isReached: boolean;
}

export function agyQuotaOf(quota: InstanceQuota | undefined): ProviderQuota | null {
  return quota?.providers?.find(({ provider }) => provider === AGY) ?? null;
}

function barFor(window: ProviderQuotaWindow, observedAt: string, now: number): QuotaBar {
  const { kind, minutes, percent, resetsAt } = window;
  const isShort = kind === 'fiveHour' || (minutes !== undefined && minutes <= DAY_MINUTES);
  const bar = barOf(
    {
      window: isShort ? 'five_hour' : 'weekly',
      usedPercent: percent,
      ...(minutes === undefined ? {} : { minutes }),
      ...(resetsAt ? { resetsAt } : {}),
      observedAt,
    },
    now,
  );
  return minutes === undefined && kind === 'other'
    ? { ...bar, key: 'other', span: { kind: 'other' } }
    : bar;
}

export function agyQuotaGroups(quota: ProviderQuota, now: number): AgyQuotaGroup[] {
  return quota.groups.map(({ id, name, windows, isReached }) => ({
    id,
    name: name ?? null,
    bars: windows.map((window) => barFor(window, quota.readAt ?? '', now)),
    isReached: isReached && !windows.some(({ percent }) => percent >= 100),
  }));
}

/** What a group of models is called: Google's own name for one this app has no word for. */
export function quotaGroupName(t: TFunction, { id, name }: Pick<AgyQuotaGroup, 'id' | 'name'>) {
  if (id === 'gemini') return t('agy.account.usage.gemini');
  return name ?? t(`agy.account.usage.${id === '' ? 'all' : 'other'}`);
}
