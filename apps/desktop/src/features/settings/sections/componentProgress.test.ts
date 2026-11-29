import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import type { ComponentState } from '@/ipc/types';
import type { Format } from '@/lib/useFormat';
import { componentProgress } from './componentProgress';

const t = ((key: string) => key) as unknown as TFunction;
const format = { mebibytes: (value: number) => `${value} MB` } as unknown as Format;

function percentOf(state: ComponentState): number | undefined {
  return componentProgress(state, format, t)?.value;
}

describe('componentProgress', () => {
  it('only moves forward from downloading to unpacking', () => {
    const steps: ComponentState[] = [
      { kind: 'downloading', receivedMib: 0, totalMib: 1100, percent: 0 },
      { kind: 'downloading', receivedMib: 550, totalMib: 1100, percent: 50 },
      { kind: 'downloading', receivedMib: 1100, totalMib: 1100, percent: 100 },
      { kind: 'extracting', percent: 0 },
      { kind: 'extracting', percent: 60 },
      { kind: 'extracting', percent: 100 },
    ] as ComponentState[];
    const values = steps.map(percentOf);
    expect(values[0]).toBe(0);
    expect(values.at(-1)).toBe(100);
    for (let index = 1; index < values.length; index++) {
      expect(values[index]).toBeGreaterThanOrEqual(values[index - 1] ?? 0);
    }
  });

  it('cannot tell how far it is while the size is unknown', () => {
    expect(percentOf({ kind: 'resolving' } as ComponentState)).toBeUndefined();
    expect(percentOf({ kind: 'extracting', percent: null } as ComponentState)).toBeUndefined();
  });
});
