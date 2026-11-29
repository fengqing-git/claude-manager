import { describe, expect, it } from 'vitest';
import type { InstanceUsage } from './types';
import { cpuShare, diskRate, readUsage, shareOf, USAGE_HISTORY, USAGE_INTERVAL } from './usage';

const GIB = 1024 ** 3;

function usage(patch: Partial<InstanceUsage> = {}): InstanceUsage {
  return {
    cpuCores: 0.5,
    cpus: 4,
    memory: GIB,
    memoryLimit: 4 * GIB,
    diskRead: 1000,
    diskWrite: 500,
    diskUsed: 3 * GIB,
    diskSize: 32 * GIB,
    linux: null,
    ...patch,
  };
}

describe('usage readings', () => {
  it('turn cores into a share of the account’s processors, held between 0 and 1', () => {
    expect(cpuShare(usage())).toBe(0.125);
    expect(cpuShare(usage({ cpuCores: 5.2 }))).toBe(1);
    expect(cpuShare(usage({ cpuCores: null }))).toBeNull();
    expect(cpuShare(usage({ cpus: 0 }))).toBeNull();
  });

  it('add reads and writes, and know nothing until one of them is known', () => {
    expect(diskRate(usage())).toBe(1500);
    expect(diskRate(usage({ diskRead: null }))).toBe(500);
    expect(diskRate(usage({ diskRead: null, diskWrite: null }))).toBeNull();
  });

  it('measure a share of a limit only when both are known', () => {
    expect(shareOf(GIB, 4 * GIB)).toBe(0.25);
    expect(shareOf(5 * GIB, 4 * GIB)).toBe(1);
    expect(shareOf(null, 4 * GIB)).toBeNull();
    expect(shareOf(GIB, 0)).toBeNull();
  });

  it('keep two minutes of each line, oldest first', () => {
    let reading = readUsage(null, usage({ cpuCores: 0 }), 0);
    for (let index = 1; index <= USAGE_HISTORY + 5; index += 1) {
      reading = readUsage(reading, usage({ cpuCores: index / 100 }), index * USAGE_INTERVAL);
    }
    expect(reading.cpu).toHaveLength(USAGE_HISTORY);
    expect(reading.cpu.at(-1)).toBeCloseTo((USAGE_HISTORY + 5) / 400);
    expect(reading.memory).toHaveLength(USAGE_HISTORY);
  });

  it('repeat the last value for a figure that could not be read, and skip it at the start', () => {
    let reading = readUsage(null, usage({ memory: null, cpuCores: null }), 0);
    expect(reading.memory).toEqual([]);
    expect(reading.cpu).toEqual([]);
    reading = readUsage(reading, usage({ memory: 2 * GIB }), USAGE_INTERVAL);
    reading = readUsage(reading, usage({ memory: null }), 2 * USAGE_INTERVAL);
    expect(reading.memory).toEqual([2 * GIB, 2 * GIB]);
  });

  it('start the lines over after a long gap', () => {
    const before = readUsage(readUsage(null, usage(), 0), usage(), USAGE_INTERVAL);
    expect(before.cpu).toHaveLength(2);
    const after = readUsage(before, usage({ cpuCores: 2 }), USAGE_INTERVAL * 20);
    expect(after.cpu).toEqual([0.5]);
  });
});
