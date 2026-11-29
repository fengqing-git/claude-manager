// Each helper account's Claude usage, as the daemon reads it from the account's Claude Code: the
// 5-hour and the weekly window, and what that means for taking new tasks.
import { NEARLY_FULL_PERCENT } from '@/features/team/quotaModel';
import type { Methods } from '../methods';
import type { TeamAccountQuota } from '../types';
import { ids } from './fixtures';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** When Personal's 5-hour window resets, which its waiting tasks wait for. */
export const personalReset = (now: number) => new Date(now + 2 * HOUR).toISOString();

/**
 * Research reached its weekly limit for three days, Personal nearly filled its 5-hour window
 * (it takes no new tasks), Work has room.
 */
export function sampleQuota(now: number): TeamAccountQuota[] {
  const at = (ms: number) => new Date(now + ms).toISOString();
  return [
    {
      helper: ids.research,
      name: 'Research',
      windows: [
        {
          window: 'five_hour',
          usedPercent: 38,
          resetsAt: at(3 * HOUR),
          observedAt: at(-6 * MINUTE),
        },
        {
          window: 'weekly',
          usedPercent: 100,
          resetsAt: at(3 * DAY),
          isLimited: true,
          observedAt: at(-6 * MINUTE),
        },
      ],
      state: 'limited',
      window: 'weekly',
      until: at(3 * DAY),
    },
    {
      helper: ids.personal,
      name: 'Personal',
      windows: [
        {
          window: 'five_hour',
          usedPercent: 93,
          resetsAt: personalReset(now),
          observedAt: at(-12 * MINUTE),
        },
        { window: 'weekly', usedPercent: 71, resetsAt: at(4 * DAY), observedAt: at(-12 * MINUTE) },
      ],
      state: 'nearly_full',
      window: 'five_hour',
      until: personalReset(now),
    },
    {
      helper: ids.work,
      name: 'Work',
      windows: [
        {
          window: 'five_hour',
          usedPercent: 45,
          resetsAt: at(4 * HOUR),
          observedAt: at(-3 * MINUTE),
        },
        { window: 'weekly', usedPercent: 62, resetsAt: at(5 * DAY), observedAt: at(-3 * MINUTE) },
      ],
      state: 'available',
    },
  ];
}

export class MockQuota {
  private quota: TeamAccountQuota[] = [];

  constructor(private readonly runtime: MockRuntime) {}

  /** Replaces every account's usage, and tells every window. */
  set(quota: TeamAccountQuota[]): void {
    this.quota = structuredClone(quota);
    this.runtime.emit({ event: 'team.quota', data: structuredClone(this.quota) });
  }

  /**
   * A person has the account try now (`team.endRest`), as the daemon does: each current reading
   * at a limit or close to one reads as not yet read until its next run says again.
   */
  lift(helper: string): void {
    const now = this.runtime.now();
    let isLifted = false;
    const quota = this.quota.map((entry) => {
      if (entry.helper !== helper) return entry;
      const windows = entry.windows.map((reading) => {
        const holdsBack =
          reading.isLimited === true ||
          (reading.usedPercent ?? 0) >= NEARLY_FULL_PERCENT[reading.window];
        const isCurrent = reading.resetsAt === undefined || Date.parse(reading.resetsAt) > now;
        if (!holdsBack || !isCurrent) return reading;
        isLifted = true;
        return {
          window: reading.window,
          resetsAt: reading.resetsAt,
          observedAt: new Date(now).toISOString(),
        };
      });
      return { helper: entry.helper, name: entry.name, windows, state: 'available' as const };
    });
    if (isLifted) this.set(quota);
  }

  /** Whether an account takes no new tasks for its usage, and until when. */
  resting(helper: string): TeamAccountQuota | undefined {
    const quota = this.quota.find((entry) => entry.helper === helper);
    if (!quota || quota.state === 'available' || !quota.until) return undefined;
    return Date.parse(quota.until) > this.runtime.now() ? quota : undefined;
  }

  handlers() {
    return {
      'team.quota': () => structuredClone(this.quota),
    } satisfies { 'team.quota': Handler<'team.quota'> };
  }
}

const kept = new WeakMap<MockRuntime, MockQuota>();

export function quotaOf(runtime: MockRuntime): MockQuota {
  let quota = kept.get(runtime);
  if (!quota) {
    quota = new MockQuota(runtime);
    kept.set(runtime, quota);
  }
  return quota;
}
