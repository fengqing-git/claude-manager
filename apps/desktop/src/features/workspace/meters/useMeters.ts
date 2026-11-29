import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { isIdle, type TrafficReading } from '@/ipc/traffic';
import type { InstanceUsage } from '@/ipc/types';
import { cpuShare, diskRate, NEARLY_FULL, shareOf, type UsageReading } from '@/ipc/usage';
import type { SparklineScale } from '@/lib/sparkline';
import { trailingAverage, withoutLeadingZeros } from '@/lib/sparkline';
import { useFormat } from '@/lib/useFormat';

export type MeterKey = 'cpu' | 'memory' | 'disk' | 'network';

/** One meter as the capsule and the details show it. */
export interface Meter {
  key: MeterKey;
  label: string;
  /** The figure, `null` while it is not known yet. */
  value: string | null;
  unit: string;
  /**
   * Oldest first; `capacity` points span the line's box. The lines fill the box from the first
   * reading and scroll once they hold their two minutes.
   */
  line: readonly number[];
  capacity: number;
  scale: SparklineScale;
  /** A level shown beside the line (the disk's space), 0 to 1. */
  level: number | null;
  /** The level is close to full: only its gauge takes the warning color. */
  isLevelNearlyFull: boolean;
  /** Close to a limit: drawn in the warning color. */
  isNearlyFull: boolean;
  /** Nothing moving: the figure steps back. */
  isQuiet: boolean;
  /** What a screen reader and the tooltip say. */
  summary: string;
}

/** CPU lines scale to their busiest moment, but never so far that idle noise fills the box. */
const CPU_FLOOR = 0.2;
/** The network line: a minute of seconds, smoothed like the old traffic capsule. */
const TRAFFIC_SMOOTHING = 5;
const TRAFFIC_FEWEST = 8;
/** Under this many bytes a second both ways, the disk counts as quiet. */
const QUIET_DISK = 1024;
const EMPTY: readonly number[] = [];

/** The four meters of a running account, from its latest readings. */
export function useMeters(
  reading: UsageReading | undefined,
  traffic: TrafficReading | null,
): Meter[] {
  const { t } = useTranslation();
  const format = useFormat();
  return useMemo(() => {
    const usage: InstanceUsage | undefined = reading?.usage;
    const unknown = t('meters.unknown');

    const cpu = usage ? cpuShare(usage) : null;
    const cpuLine = reading?.cpu ?? EMPTY;
    const cpuValue = cpu === null ? null : format.percent(cpu);
    const cores = usage?.cpuCores ?? null;
    const recentCpu = cpuLine.slice(-3);

    const memory = usage?.memory ?? null;
    const memoryLimit = usage?.memoryLimit ?? 0;
    const memoryShare = shareOf(memory, memoryLimit);
    const memoryText = memory === null ? null : format.meterSize(memory);
    const limitText = format.meterSize(memoryLimit);

    const disk = usage ? diskRate(usage) : null;
    const diskText = disk === null ? null : format.trafficRate(disk);
    const diskLevel = usage ? shareOf(usage.diskUsed, usage.diskSize) : null;
    const read = format.trafficRate(usage?.diskRead ?? 0);
    const write = format.trafficRate(usage?.diskWrite ?? 0);
    const diskUsed = usage?.diskUsed == null ? null : format.meterSize(usage.diskUsed);
    const diskSize = format.meterSize(usage?.diskSize ?? 0);

    const isTrafficQuiet = !traffic || isIdle(traffic);
    const up = traffic && !isTrafficQuiet ? traffic.sample.up : 0;
    const down = traffic && !isTrafficQuiet ? traffic.sample.down : 0;
    const speed = format.trafficRate(up + down);
    const upRate = format.trafficRate(up);
    const downRate = format.trafficRate(down);
    const trafficLine = withoutLeadingZeros(
      trailingAverage(traffic?.history ?? EMPTY, TRAFFIC_SMOOTHING),
      TRAFFIC_FEWEST,
    );

    const join = (part: { value: string; unit: string }) => `${part.value} ${part.unit}`;
    return [
      {
        key: 'cpu',
        label: t('meters.cpu'),
        value: cpuValue,
        unit: '%',
        line: cpuLine,
        capacity: cpuLine.length,
        scale: { top: Math.max(CPU_FLOOR, ...cpuLine), isLinear: true },
        level: null,
        isLevelNearlyFull: false,
        isNearlyFull: recentCpu.length === 3 && recentCpu.every((share) => share >= NEARLY_FULL),
        isQuiet: cpu !== null && cpu < 0.01,
        summary: t('meters.cpuSummary', {
          percent: cpuValue ?? unknown,
          cores: cores === null ? unknown : format.cores(cores),
          cpus: usage?.cpus ?? 0,
        }),
      },
      {
        key: 'memory',
        label: t('meters.memory'),
        value: memoryText?.value ?? null,
        unit: memoryText?.unit ?? 'GB',
        line: reading?.memory ?? EMPTY,
        capacity: reading?.memory.length ?? 0,
        scale: { top: memoryLimit, isLinear: true },
        level: null,
        isLevelNearlyFull: false,
        isNearlyFull: memoryShare !== null && memoryShare >= NEARLY_FULL,
        isQuiet: false,
        summary: t('meters.memorySummary', {
          used: memoryText ? join(memoryText) : unknown,
          limit: join(limitText),
        }),
      },
      {
        key: 'disk',
        label: t('meters.disk'),
        value: diskText?.value ?? null,
        unit: diskText?.unit ?? 'KB/s',
        line: reading?.disk ?? EMPTY,
        capacity: reading?.disk.length ?? 0,
        scale: {},
        level: diskLevel,
        isLevelNearlyFull: diskLevel !== null && diskLevel >= NEARLY_FULL,
        isNearlyFull: false,
        isQuiet: disk !== null && disk < QUIET_DISK,
        summary: t('meters.diskSummary', {
          read: join(read),
          write: join(write),
          used: diskUsed ? join(diskUsed) : unknown,
          size: join(diskSize),
        }),
      },
      {
        key: 'network',
        label: t('meters.network'),
        value: traffic ? speed.value : null,
        unit: speed.unit,
        line: trafficLine,
        capacity: trafficLine.length,
        scale: {},
        level: null,
        isLevelNearlyFull: false,
        isNearlyFull: false,
        isQuiet: isTrafficQuiet,
        summary: t('meters.networkSummary', {
          up: join(upRate),
          down: join(downRate),
          totals: t('traffic.totals', {
            sent: format.trafficTotal(traffic?.sample.sent ?? 0),
            received: format.trafficTotal(traffic?.sample.received ?? 0),
          }),
        }),
      },
    ];
  }, [reading, traffic, t, format]);
}
