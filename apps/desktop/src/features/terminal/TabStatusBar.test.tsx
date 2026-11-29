import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ChatHostRecovery } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TabStatusBar } from './TabStatusBar';

const stopped: ChatHostRecovery = {
  state: 'stopped',
  cause: 'claudeEnded',
  attempt: 3,
  at: '2026-11-21T08:00:00Z',
};
const ended = { endedByStop: false, exitCode: 1 };

describe('the bar under an ended chat tab', () => {
  it('says the daemon stopped rebuilding and why, and 繼續 takes it up', async () => {
    const onReopen = vi.fn();
    const { user, unmount } = renderWithProviders(
      <TabStatusBar tab={ended} recovery={stopped} onReopen={onReopen} onClose={() => {}} />,
    );
    expect(await screen.findByRole('status')).toHaveTextContent(
      'Claude Code 意外結束，對話接連中斷 3 次，已停止自動重新接上。',
    );
    await user.click(screen.getByRole('button', { name: '繼續' }));
    expect(onReopen).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('keeps its own words while a rebuild is under way, or none was needed', async () => {
    const { unmount } = renderWithProviders(
      <TabStatusBar
        tab={ended}
        recovery={{ ...stopped, state: 'rebuilding' }}
        onReopen={() => {}}
        onClose={() => {}}
      />,
    );
    expect(await screen.findByRole('status')).toHaveTextContent('工作階段已結束，離開碼 1');
    expect(screen.getByRole('button', { name: '重新開啟' })).toBeInTheDocument();
    unmount();
  });
});
