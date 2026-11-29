import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useNow } from './useFormat';

describe('useNow', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-11-19T00:00:00Z'));
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('ticks on its interval', () => {
    const { result } = renderHook(() => useNow(1000));
    const start = result.current;
    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(result.current - start).toBe(3000);
  });

  it('stands still while inactive and catches up once active', () => {
    let renders = 0;
    const { result, rerender } = renderHook(
      ({ isActive }: { isActive: boolean }) => {
        renders += 1;
        return useNow(1000, isActive);
      },
      { initialProps: { isActive: false } },
    );
    const start = result.current;
    const rendersBefore = renders;
    act(() => {
      vi.advanceTimersByTime(10_000);
    });
    expect(renders).toBe(rendersBefore);
    expect(result.current).toBe(start);

    rerender({ isActive: true });
    expect(result.current - start).toBe(10_000);
  });
});
