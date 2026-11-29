import { act, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { createMockConnection } from '@/ipc/mock';
import { goalIds, sampleGoals, sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LeadTranscript } from './LeadTranscript';

const KEY = 'lead-pending-test';

afterEach(() => {
  act(() => useChatStore.getState().remove(KEY));
});

describe('監工’s conversation while it is still being read', () => {
  it('keeps what the person queued in view under the placeholder', async () => {
    const now = Date.now();
    const team = sampleTeams(now).find((one) => one.id === teamIds.app);
    const goal = sampleGoals(now).find((one) => one.id === goalIds.scroll);
    if (!team || !goal) throw new Error('no sample team or goal');
    act(() => {
      useChatStore.getState().begin(KEY);
      useChatStore
        .getState()
        .updateWaiting(KEY, () => [
          { id: 'w1', text: '先看 Windows 的捲動', images: [], state: 'waiting' },
        ]);
    });
    const connection = createMockConnection({ live: false, latency: 0 });
    renderWithProviders(
      <LeadTranscript chatKey={KEY} team={team} goal={goal} label="監工主對話" />,
      { connection },
    );
    expect(await screen.findByRole('status', { name: '正在讀取跟監工的對話' })).toBeInTheDocument();
    const waiting = screen.getByRole('region', { name: '等著送給監工的訊息' });
    expect(within(waiting).getByText('先看 Windows 的捲動')).toBeVisible();
    connection.dispose();
  });
});
