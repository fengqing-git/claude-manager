import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useHostRecoveries } from '@/features/terminal/hostRecovery';
import type { ChatHostRecovery } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RecoveryNote } from './RecoveryNote';

const rebuilding: ChatHostRecovery = {
  state: 'rebuilding',
  cause: 'claudeEnded',
  attempt: 1,
  at: '2026-11-21T08:00:00Z',
};

const set = (recovery: ChatHostRecovery | null) =>
  act(() => useHostRecoveries.setState({ tabs: recovery ? { 'tab-1': recovery } : {} }));

afterEach(() => useHostRecoveries.setState({ tabs: {} }));

describe('the rebuilding note above the box', () => {
  it('says what broke and that typing goes on, quietly, only while it is rebuilt', async () => {
    const { unmount } = renderWithProviders(
      <>
        <span>tab</span>
        <RecoveryNote tabId="tab-1" />
      </>,
    );
    await screen.findByText('tab');
    expect(screen.queryByRole('status')).toBeNull();
    set(rebuilding);
    const note = screen.getByRole('status');
    expect(note).toHaveTextContent(
      'Claude Code 意外結束了，正在重新開啟…可以照常輸入，接上後就會送出。',
    );
    expect(note).not.toHaveTextContent('第');
    set({ ...rebuilding, cause: 'bridgeEnded', attempt: 2 });
    expect(screen.getByRole('status')).toHaveTextContent(
      '和 Claude Code 的連線中斷了，正在重新接上…第 2 次 · 可以照常輸入',
    );
    set({ ...rebuilding, state: 'stopped', attempt: 3 });
    expect(screen.queryByRole('status')).toBeNull();
    set(null);
    expect(screen.queryByRole('status')).toBeNull();
    unmount();
  });

  it('reads an unknown cause as an interruption, in every language', async () => {
    set({ ...rebuilding, cause: 'unknown' });
    const { unmount } = renderWithProviders(<RecoveryNote tabId="tab-1" />, { language: 'en' });
    expect(await screen.findByRole('status')).toHaveTextContent(
      'The conversation was interrupted. Reconnecting…',
    );
    unmount();
  });
});
