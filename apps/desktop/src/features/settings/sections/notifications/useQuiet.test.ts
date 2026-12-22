import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useQuietEnd } from './useQuiet';

const NOW = Date.parse('2026-12-22T10:30:00Z');
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const quietFor = (milliseconds: number) => {
  const end = new Date(NOW + milliseconds).toISOString();
  return renderHook(() => useQuietEnd(end));
};

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'Date'] });
  vi.setSystemTime(NOW);
});

afterEach(() => {
  vi.useRealTimers();
});

describe('useQuietEnd', () => {
  it('is not quiet, and waits for nothing, without an end or past it', () => {
    expect(renderHook(() => useQuietEnd(null)).result.current).toBeNull();
    expect(quietFor(-HOUR).result.current).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('waits for the end with a single timer', () => {
    const { result, unmount } = quietFor(HOUR);
    expect(result.current).toBe(NOW + HOUR);
    expect(vi.getTimerCount()).toBe(1);
    act(() => {
      vi.advanceTimersByTime(HOUR - 1);
    });
    expect(result.current).toBe(NOW + HOUR);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
    unmount();
  });

  it('follows a new end, and leaves no timer behind', () => {
    const { result, rerender, unmount } = renderHook((end: string | null) => useQuietEnd(end), {
      initialProps: new Date(NOW + HOUR).toISOString(),
    });
    rerender(new Date(NOW + 2 * HOUR).toISOString());
    expect(vi.getTimerCount()).toBe(1);
    act(() => {
      vi.advanceTimersByTime(HOUR);
    });
    expect(result.current).toBe(NOW + 2 * HOUR);
    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('looks again when the window is back, as timers stand still during sleep', () => {
    const { result } = quietFor(HOUR);
    vi.setSystemTime(NOW + HOUR);
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(result.current).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('never spins on an end further away than a timer can wait', () => {
    const { result } = quietFor(40 * DAY);
    act(() => {
      vi.advanceTimersByTime(30 * DAY);
    });
    expect(result.current).toBe(NOW + 40 * DAY);
    expect(vi.getTimerCount()).toBe(1);
    act(() => {
      vi.advanceTimersByTime(10 * DAY);
    });
    expect(result.current).toBeNull();
  });
});
