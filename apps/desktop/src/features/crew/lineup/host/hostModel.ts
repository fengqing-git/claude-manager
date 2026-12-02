// 陣容's 「這台電腦」 card as data: how much of this computer's memory is in use, where the
// scheduler's reserve starts, and whether new agent runs wait for memory (docs/protocol.md
// 〈這台電腦的用量〉).
import type { HostUsage } from '@/ipc/types';

/** A reading older than this, once the card is back on screen, shows faded until the next. */
export const FRESH_FOR_MS = 6_000;

export interface HostShares {
  /** Memory in use, 0–100 of the total. */
  usedPercent: number;
  /** The reserve, 0–100 of the total: the bar's last stretch. */
  reservePercent: number;
  /** Less is available than the reserve: new agent runs and Linux wait. */
  isLow: boolean;
  /** Processors busy, 0–100, whole; null when not read. */
  cpuPercent: number | null;
}

const percentOf = (part: number, whole: number) =>
  whole > 0 ? Math.min(100, Math.max(0, (part / whole) * 100)) : 0;

export function hostShares(usage: HostUsage): HostShares {
  const total = Math.max(0, usage.memoryTotal);
  const available = Math.min(total, Math.max(0, usage.memoryAvailable));
  return {
    usedPercent: percentOf(total - available, total),
    reservePercent: percentOf(Math.max(0, usage.memoryReserve), total),
    isLow: available < usage.memoryReserve,
    cpuPercent:
      usage.cpuPercent === undefined || !Number.isFinite(usage.cpuPercent)
        ? null
        : Math.round(Math.min(100, Math.max(0, usage.cpuPercent))),
  };
}

/** What the card's status line says about the reading it shows. */
export type HostFreshness = 'live' | 'catching_up' | 'unreadable' | 'loading';

export function freshnessOf({
  hasData,
  isError,
  updatedAt,
  now,
}: {
  hasData: boolean;
  isError: boolean;
  updatedAt: number;
  now: number;
}): HostFreshness {
  if (isError) return 'unreadable';
  if (!hasData) return 'loading';
  return now - updatedAt > FRESH_FOR_MS ? 'catching_up' : 'live';
}
