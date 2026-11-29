import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { outcomeToast, useWorktreeToasts } from './useWorktreeToasts';
import type { CloseOutcome } from './worktreeClose';

/** Who listens for outcomes, as the real queue keeps them. */
const outcomes = vi.hoisted(() => ({ listeners: new Set<(outcome: unknown) => void>() }));

vi.mock('./worktreeClose', async (original) => ({
  ...(await original<typeof import('./worktreeClose')>()),
  onCloseOutcome: (listener: (outcome: unknown) => void) => {
    outcomes.listeners.add(listener);
    return () => outcomes.listeners.delete(listener);
  },
}));

const t = i18n.t.bind(i18n);
const outcome = (change: Partial<CloseOutcome>): CloseOutcome => ({
  kind: 'removed',
  name: 'fix-login',
  reason: '',
  ...change,
});
const tell = (told: CloseOutcome) =>
  act(() => {
    for (const listener of [...outcomes.listeners]) listener(told);
  });

function Listener() {
  useWorktreeToasts();
  return null;
}

afterEach(() => {
  toastQueue.clear();
  outcomes.listeners.clear();
});

describe('what became of a closed tab’s worktree', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('is good news when it was removed, also when it was already gone', () => {
    expect(outcomeToast(outcome({}), t)).toEqual({
      title: '已移除 worktree fix-login',
      tone: 'success',
    });
    expect(outcomeToast(outcome({ reason: 'gone' }), t).tone).toBe('success');
  });

  it('is a plain word when it was kept, with the way back to it', () => {
    expect(outcomeToast(outcome({ kind: 'kept' }), t)).toEqual({
      title: '已保留 worktree fix-login，可以從 Worktree 清單接回。',
    });
  });

  it('is a warning when something still held it', () => {
    const told = (reason: CloseOutcome['reason']) =>
      outcomeToast(outcome({ kind: 'failed', reason }), t);
    expect(told('busy')).toEqual({
      title: '有程式正在使用 worktree fix-login，沒有移除。',
      tone: 'warn',
    });
    expect(told('locked')).toEqual({
      title: 'worktree fix-login 被鎖定，可能有子代理或背景工作階段正在使用，沒有移除。',
      tone: 'warn',
    });
    expect(told('dirty')).toEqual({
      title: 'worktree fix-login 剛剛有了新的變更，沒有移除。',
      tone: 'warn',
    });
  });

  it('is an error when the removal failed for any other reason', () => {
    for (const reason of ['failed', 'refused', ''] as const) {
      expect(outcomeToast(outcome({ kind: 'failed', reason }), t)).toEqual({
        title: '無法移除 worktree fix-login。',
        tone: 'error',
      });
    }
  });
});

describe('the window that closed the tab', () => {
  it('tells each outcome as it comes, and stops listening when it goes', async () => {
    const { unmount } = renderWithProviders(<Listener />);
    await waitFor(() => expect(outcomes.listeners.size).toBe(1));

    await tell(outcome({}));
    expect(await screen.findByText('已移除 worktree fix-login')).toBeInTheDocument();
    await tell(outcome({ kind: 'failed', name: 'bench-cache', reason: 'busy' }));
    expect(
      await screen.findByText('有程式正在使用 worktree bench-cache，沒有移除。'),
    ).toBeInTheDocument();

    unmount();
    expect(outcomes.listeners.size).toBe(0);
  });
});
