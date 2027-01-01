import { act, screen, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useHostRecoveries } from '@/features/terminal/hostRecovery';
import type { QueuedMessage } from '@/gen/proto';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { createDaemonChat, withdraw } from '../viewer/daemonState';
import { feedViewer, putDaemonChat } from '../viewer/daemonStore';
import { chatRef, DaemonLog } from '../viewer/fixtures/daemonLog';
import { WaitingList } from './WaitingList';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));

const TAB = 'tab-daemon-queue';

const queued = (id: string, text: string, isFailed = false): QueuedMessage => ({
  id,
  key: `send-${id}`,
  text,
  images: [{ id: `${id}-img`, mediaType: 'image/png', bytes: 3, thumbnail: 'AAAA' }],
  isFailed,
});

beforeEach(() => {
  useChatStore.setState({ chats: {}, viewers: {} });
  useHostRecoveries.setState({ tabs: {} });
});

describe('the waiting list on the daemon’s engine', () => {
  it('draws the daemon’s queue, its pictures from their thumbnails, a failed head first', async () => {
    const log = new DaemonLog();
    log.queue = [queued('q1', 'look at this', true), queued('q2', 'then this')];
    putDaemonChat(TAB, createDaemonChat(chatRef()));
    act(() => {
      feedViewer(TAB, { kind: 'opened', opened: log.opened() });
    });
    renderWithProviders(
      <WaitingList
        tabId={TAB}
        onTakeBack={vi.fn()}
        onDiscard={vi.fn()}
        onSendNow={vi.fn()}
        onEmptied={vi.fn()}
      />,
    );
    const region = await screen.findByRole('region', { name: '等待中的訊息' });
    expect(within(region).getByText('look at this')).toBeVisible();
    expect(within(region).getByText('then this')).toBeVisible();
    expect(useChatStore.getState().chats[TAB]?.waiting.map((entry) => entry.state)).toEqual([
      'failed',
      'waiting',
    ]);
    expect(useChatStore.getState().chats[TAB]?.waiting[0]?.images[0]?.preview).toBe(
      'data:image/png;base64,AAAA',
    );
    // An entry taken back leaves the list before the daemon says so.
    act(() => useChatStore.getState().changeViewer(TAB, (state) => withdraw(state, 'q1')));
    expect(within(region).queryByText('look at this')).toBeNull();
    expect(within(region).getByText('then this')).toBeVisible();
  });

  it('goes once there is a place for its conversation, and cannot be sent before', async () => {
    const log = new DaemonLog();
    log.queue = [queued('q1', 'then this')];
    putDaemonChat(TAB, createDaemonChat(chatRef()));
    act(() => feedViewer(TAB, { kind: 'opened', opened: log.opened() }));
    const recovery = { cause: 'unknown', attempt: 0, at: '2026-12-31T08:00:00Z' } as const;
    useHostRecoveries.setState({ tabs: { [TAB]: { ...recovery, state: 'waitingForPlace' } } });
    renderWithProviders(
      <WaitingList
        tabId={TAB}
        onTakeBack={vi.fn()}
        onDiscard={vi.fn()}
        onSendNow={vi.fn()}
        onEmptied={vi.fn()}
      />,
    );
    const region = await screen.findByRole('region', { name: '等待中的訊息' });
    expect(within(region).getByText('1 則等待中 · 有位子後送出')).toBeVisible();
    expect(within(region).queryByRole('button', { name: '立即送出' })).toBeNull();
    expect(within(region).getByRole('button', { name: '收回' })).toBeVisible();
    act(() => useHostRecoveries.setState({ tabs: {} }));
    expect(within(region).getByRole('button', { name: '立即送出' })).toBeVisible();
  });
});
