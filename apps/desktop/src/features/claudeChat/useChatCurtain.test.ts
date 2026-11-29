import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatPhase } from './chatModel';
import { useChatCurtain, WORKTREE_CURTAIN_MS } from './useChatCurtain';

const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('the curtain over a starting chat tab', () => {
  it('lifts after four seconds, so a dialog that holds the CLI up shows in the terminal', () => {
    const { result } = renderHook(() => useChatCurtain('starting'));
    expect(result.current).toBe(true);
    pass(3999);
    expect(result.current).toBe(true);
    pass(1);
    expect(result.current).toBe(false);
  });

  it('holds for twenty seconds while a worktree is being made', () => {
    const { result } = renderHook(() => useChatCurtain('waiting', WORKTREE_CURTAIN_MS));
    pass(19_999);
    expect(result.current).toBe(true);
    pass(1);
    expect(result.current).toBe(false);
  });

  it('lifts at once when the plugin says hello, and is ready for the next start', () => {
    const { result, rerender } = renderHook(
      ({ phase }: { phase: ChatPhase }) => useChatCurtain(phase, WORKTREE_CURTAIN_MS),
      { initialProps: { phase: 'waiting' as ChatPhase } },
    );
    pass(5000);
    rerender({ phase: 'active' });
    expect(result.current).toBe(false);

    rerender({ phase: 'starting' });
    expect(result.current).toBe(true);
    pass(WORKTREE_CURTAIN_MS);
    expect(result.current).toBe(false);
  });

  it('never covers a tab with no chat', () => {
    const { result } = renderHook(() => useChatCurtain(undefined));
    expect(result.current).toBe(false);
  });
});
