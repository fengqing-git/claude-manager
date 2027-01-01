// What an account's card says of its quotas: for each of its agents that was read, the windows
// that reading gives and no other, and whatever else is used up; or that it is paid by use.
import { type AgyQuotaGroup, agyQuotaGroups, agyQuotaOf } from '@/features/agyAccount/agyQuota';
import { providersOf } from '@/features/claudeChat/provider';
import { isPaidByUse } from '@/features/quota/paidByUse';
import { barOf, type QuotaBar } from '@/features/quota/quotaBars';
import type {
  CodexQuotaWindow,
  InstanceQuota,
  InstanceView,
  Provider,
  TeamQuotaWindow,
} from '@/ipc/types';

/**
 * A limit that none of the windows is: the one a company or a workspace sets its people, or one
 * nobody named.
 */
export type BareLimit = 'workspace' | 'unnamed';

export interface QuotaGroup {
  provider: Provider;
  bars: QuotaBar[];
  /** Where groups of its models have windows of their own: those, in place of `bars`. */
  parts?: readonly AgyQuotaGroup[];
  limit: BareLimit | null;
  /** When it was read. */
  readAt: number | null;
  /** There is no plan whose quota could be told, and nothing of one is. */
  isPaidByUse: boolean;
}

type Reading = Omit<QuotaGroup, 'provider' | 'isPaidByUse'>;

const DAY_MINUTES = 1440;
const NOTHING: Reading = { bars: [], limit: null, readAt: null };

const timeOf = (at: string | null | undefined): number | null => (at ? Date.parse(at) : null);

function claudeReading({ fiveHour, weekly, readAt }: InstanceQuota, now: number): Reading {
  const barsOf = (window: TeamQuotaWindow, read: InstanceQuota['weekly']): QuotaBar[] =>
    read
      ? [
          barOf(
            {
              window,
              usedPercent: read.percent,
              ...(read.resetsAt ? { resetsAt: read.resetsAt } : {}),
              observedAt: readAt ?? '',
            },
            now,
          ),
        ]
      : [];
  return {
    bars: [...barsOf('five_hour', fiveHour), ...barsOf('weekly', weekly)],
    limit: null,
    readAt: timeOf(readAt),
  };
}

function codexBar(window: CodexQuotaWindow, observedAt: string, now: number): QuotaBar {
  const { minutes, percent, resetsAt } = window;
  const isShort = window.kind === 'fiveHour' || (minutes !== undefined && minutes <= DAY_MINUTES);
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
  return minutes === undefined && window.kind === 'other'
    ? { ...bar, key: 'other', span: { kind: 'other' } }
    : bar;
}

function codexReading({ codex }: InstanceQuota, now: number): Reading {
  if (!codex) return NOTHING;
  const bars = codex.windows.map((window) => codexBar(window, codex.readAt ?? '', now));
  const isUnnamed = codex.isReached && !codex.windows.some(({ percent }) => percent >= 100);
  return {
    bars,
    limit: codex.isWorkspaceLimit ? 'workspace' : isUnnamed ? 'unnamed' : null,
    readAt: timeOf(codex.readAt),
  };
}

function antigravityReading(quota: InstanceQuota, now: number): Reading {
  const read = agyQuotaOf(quota);
  if (!read) return NOTHING;
  const parts = agyQuotaGroups(read, now);
  return { ...NOTHING, parts, readAt: timeOf(read.readAt) };
}

const READINGS: Record<Provider, (quota: InstanceQuota, now: number) => Reading> = {
  claude: claudeReading,
  codex: codexReading,
  antigravity: antigravityReading,
};

/** One for each of the account's agents with anything to show, in the order they are named. */
export function quotaGroups(
  view: InstanceView,
  quota: InstanceQuota | undefined,
  now: number,
): QuotaGroup[] {
  return providersOf(view.instance).flatMap((provider): QuotaGroup[] => {
    if (isPaidByUse(view, provider)) return [{ provider, ...NOTHING, isPaidByUse: true }];
    if (!quota) return [];
    const reading = READINGS[provider](quota, now);
    const hasAny =
      reading.bars.length > 0 || reading.limit !== null || (reading.parts ?? []).length > 0;
    return hasAny ? [{ provider, ...reading, isPaidByUse: false }] : [];
  });
}
