import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from './chatStore';
import { useUltracodeFlash } from './useUltracodeFlash';

const TAB = 'tab';

describe('useUltracodeFlash', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    useChatStore.getState().begin(TAB);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  const turn = (isOn: boolean) => act(() => useChatStore.getState().setUltracode(TAB, isOn));

  it('flashes once when Ultracode turns on, then settles', () => {
    const { result } = renderHook(() => useUltracodeFlash(TAB));
    expect(result.current).toBe(false);
    turn(true);
    expect(result.current).toBe(true);
    act(() => vi.advanceTimersByTime(1600));
    expect(result.current).toBe(false);
  });

  it('does not flash for a tab opened with it already on', () => {
    useChatStore.getState().setUltracode(TAB, true);
    const { result } = renderHook(() => useUltracodeFlash(TAB));
    expect(result.current).toBe(false);
  });

  it('does not flash when it turns off, and stops at once if it does mid-flash', () => {
    const { result } = renderHook(() => useUltracodeFlash(TAB));
    turn(true);
    turn(false);
    expect(result.current).toBe(false);
    act(() => vi.advanceTimersByTime(2000));
    expect(result.current).toBe(false);
  });

  it('flashes again the next time it turns on', () => {
    const { result } = renderHook(() => useUltracodeFlash(TAB));
    turn(true);
    act(() => vi.advanceTimersByTime(1600));
    turn(false);
    turn(true);
    expect(result.current).toBe(true);
  });
});
