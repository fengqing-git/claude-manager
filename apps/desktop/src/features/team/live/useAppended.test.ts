import { renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { useAppended } from './useAppended';

function appended(steps: readonly { ids: string[]; isRead: boolean }[]) {
  const first = steps[0] as { ids: string[]; isRead: boolean };
  const { result, rerender } = renderHook((step) => useAppended(step.ids, step.isRead), {
    initialProps: first,
  });
  for (const step of steps.slice(1)) rerender(step);
  const last = steps[steps.length - 1] as { ids: string[] };
  return last.ids.filter((id) => result.current(id));
}

describe('rows a transcript grows by', () => {
  it('leaves what was there when it was read alone, however late it was read', () => {
    expect(
      appended([
        { ids: [], isRead: false },
        { ids: ['a', 'b'], isRead: false },
        { ids: ['a', 'b', 'c'], isRead: true },
      ]),
    ).toEqual([]);
  });

  it('names the rows added at the end since, and keeps naming them', () => {
    expect(
      appended([
        { ids: ['a', 'b'], isRead: true },
        { ids: ['a', 'b', 'c'], isRead: true },
        { ids: ['a', 'b', 'c', 'd'], isRead: true },
      ]),
    ).toEqual(['c', 'd']);
  });

  it('does not name earlier rows brought in above, nor a line set in among the rows', () => {
    expect(
      appended([
        { ids: ['c', 'd'], isRead: true },
        { ids: ['a', 'b', 'c', 'x', 'd'], isRead: true },
      ]),
    ).toEqual([]);
  });
});
