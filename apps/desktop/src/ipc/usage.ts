import type { InstanceUsage } from './types';

/** How often the account's page asks for a reading. */
export const USAGE_INTERVAL = 2000;
/** Readings kept for the lines: two minutes. */
export const USAGE_HISTORY = 60;
/** A gap this long (the page was away, the Mac slept) starts the lines over. */
const STALE_AFTER = USAGE_INTERVAL * 4;
/** Share of a limit from which a meter reads as nearly full. */
export const NEARLY_FULL = 0.9;

/** The latest reading of an account and the lines behind it, oldest first. */
export interface UsageReading {
  usage: InstanceUsage;
  at: number;
  /** Share of the account's processors in use, 0 to 1. */
  cpu: readonly number[];
  /** Bytes of memory held on this computer. */
  memory: readonly number[];
  /** Bytes a second read and written together. */
  disk: readonly number[];
}

/** Share of its processors the account keeps busy, 0 to 1; `null` before it is known. */
export function cpuShare(usage: InstanceUsage): number | null {
  if (usage.cpuCores === null || usage.cpus <= 0) return null;
  return Math.min(1, Math.max(0, usage.cpuCores / usage.cpus));
}

/** Reads and writes together, bytes a second; `null` before either is known. */
export function diskRate(usage: InstanceUsage): number | null {
  if (usage.diskRead === null && usage.diskWrite === null) return null;
  return (usage.diskRead ?? 0) + (usage.diskWrite ?? 0);
}

/** Share of a limit used, 0 to 1; `null` when either side is unknown. */
export function shareOf(used: number | null, limit: number): number | null {
  if (used === null || limit <= 0) return null;
  return Math.min(1, Math.max(0, used / limit));
}

function append(line: readonly number[], value: number | null): readonly number[] {
  // An unknown figure repeats the last one, so a line doesn't dive for a missed reading.
  const next = value ?? line.at(-1);
  if (next === undefined) return line;
  return [...line, next].slice(-USAGE_HISTORY);
}

/** Folds the next reading in; a long gap since the previous one starts the lines over. */
export function readUsage(
  previous: UsageReading | null | undefined,
  usage: InstanceUsage,
  at: number,
): UsageReading {
  const base = previous && at - previous.at <= STALE_AFTER ? previous : null;
  return {
    usage,
    at,
    cpu: append(base?.cpu ?? [], cpuShare(usage)),
    memory: append(base?.memory ?? [], usage.memory),
    disk: append(base?.disk ?? [], diskRate(usage)),
  };
}
