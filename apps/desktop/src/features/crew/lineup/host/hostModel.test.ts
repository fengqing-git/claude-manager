import { describe, expect, it } from 'vitest';
import type { HostUsage } from '@/ipc/types';
import { FRESH_FOR_MS, freshnessOf, hostShares } from './hostModel';

const GIB = 1024 ** 3;

function usage(patch: Partial<HostUsage> = {}): HostUsage {
  return {
    memoryTotal: 16 * GIB,
    memoryAvailable: 6 * GIB,
    memoryReserve: 1.6 * GIB,
    cpuPercent: 23.46,
    agentsRunning: 2,
    tasksWaitingForMemory: 0,
    observedAt: '2026-11-30T08:00:00Z',
    ...patch,
  };
}

describe('this computer’s card', () => {
  it('draws memory in use from the left and the reserve along the right end', () => {
    expect(hostShares(usage())).toEqual({
      usedPercent: 62.5,
      reservePercent: 10,
      isLow: false,
      cpuPercent: 23,
    });
  });

  it('says new agents wait once less is available than the reserve', () => {
    expect(hostShares(usage({ memoryAvailable: 1.2 * GIB })).isLow).toBe(true);
    expect(hostShares(usage({ memoryAvailable: 1.6 * GIB })).isLow).toBe(false);
  });

  it('leaves out processors it could not read, and keeps odd figures in range', () => {
    expect(hostShares(usage({ cpuPercent: undefined })).cpuPercent).toBeNull();
    expect(
      hostShares(usage({ memoryAvailable: 20 * GIB, cpuPercent: 140, memoryTotal: 16 * GIB })),
    ).toMatchObject({ usedPercent: 0, cpuPercent: 100 });
    expect(hostShares(usage({ memoryTotal: 0, memoryAvailable: 0 }))).toMatchObject({
      usedPercent: 0,
      reservePercent: 0,
    });
  });

  it('fades a reading from before a pause until the next one comes', () => {
    const now = 1_000_000;
    const at = { hasData: true, isError: false, now };
    expect(freshnessOf({ ...at, updatedAt: now - 2_000 })).toBe('live');
    expect(freshnessOf({ ...at, updatedAt: now - FRESH_FOR_MS - 1 })).toBe('catching_up');
    expect(freshnessOf({ ...at, hasData: false, updatedAt: 0 })).toBe('loading');
    expect(freshnessOf({ ...at, isError: true, updatedAt: now })).toBe('unreadable');
  });
});
