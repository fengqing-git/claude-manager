import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { showChat } from '@/features/claudeChat/chatTestKit';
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
const waiting = (id: string, state: 'waiting' | 'failed' = 'waiting') => ({
  id,
  text: id,
  images: [],
  state,
});

afterEach(() => useChatStore.setState({ chats: {} }));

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

  it('says what waits in line is sent as it goes on, only where 繼續 sends it', async () => {
    showChat('tab', { waiting: [waiting('one'), waiting('two')] });
    const held = { kind: 'ended', reason: 'instance_stopping' } as const;
    const bar = (tab: Parameters<typeof TabStatusBar>[0]['tab']) => (
      <TabStatusBar tab={tab} onReopen={() => {}} onClose={() => {}} />
    );
    const { unmount } = renderWithProviders(bar({ ...ended, id: 'tab', held }));
    expect(await screen.findByRole('status')).toHaveTextContent(
      '還有 2 則排隊的訊息，繼續後會送出',
    );
    unmount();
    for (const tab of [
      { ...ended, id: 'other', held },
      { ...ended, id: 'tab' },
    ]) {
      const again = renderWithProviders(bar(tab));
      expect(await screen.findByRole('status')).not.toHaveTextContent('排隊的訊息');
      again.unmount();
    }
  });

  it.each([
    ['a used-up limit keeps', { window: 'five_hour', resetsAt: null }, '立即送出'],
    ['was not sent', null, '再送一次'],
  ])('says that what %s takes one press more', async (_name, usageLimit, button) => {
    showChat('tab', {
      waiting: [waiting('one', 'failed'), waiting('two')],
      usageLimit,
    });
    const held = { kind: 'ended', reason: 'instance_stopping' } as const;
    const { unmount } = renderWithProviders(
      <TabStatusBar tab={{ ...ended, id: 'tab', held }} onReopen={() => {}} onClose={() => {}} />,
    );
    const bar = await screen.findByRole('status');
    expect(bar).toHaveTextContent(`還有 2 則訊息先留著，繼續後按「${button}」才會送出`);
    expect(bar).not.toHaveTextContent('繼續後會送出');
    unmount();
  });

  it('says what else there is to say on a line of its own', async () => {
    const { unmount } = renderWithProviders(
      <TabStatusBar tab={ended} note="more" onReopen={() => {}} onClose={() => {}} />,
    );
    const said = (await screen.findByText('more')).parentElement;
    expect(said).toHaveTextContent('工作階段已結束，離開碼 1');
    expect(said).toHaveAttribute('data-wraps');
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
