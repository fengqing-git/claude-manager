import { QueryClient } from '@tanstack/react-query';
import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ids, sampleSnapshot } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { applyEvent } from './events';
import { createMockConnection } from './mock';
import { useTeamQuota } from './queries';
import { queryKeys } from './queryKeys';
import type { TeamAccountQuota } from './types';

const work: TeamAccountQuota = {
  helper: ids.work,
  name: 'Work',
  windows: [
    {
      window: 'five_hour',
      usedPercent: 45,
      resetsAt: '2026-11-21T14:00:00Z',
      observedAt: '2026-11-21T10:00:00Z',
    },
  ],
  state: 'available',
};

function Probe() {
  const { data } = useTeamQuota();
  if (!data) return null;
  return (
    <ul aria-label="quota">
      {data.map((quota) => (
        <li key={quota.helper}>{`${quota.name} ${quota.state}`}</li>
      ))}
    </ul>
  );
}

describe('each helper account’s usage', () => {
  it('is read once, then kept current by the team.quota event', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = renderWithProviders(<Probe />, { connection });
    expect(await screen.findByRole('list', { name: 'quota' })).toBeEmptyDOMElement();
    expect(call).toHaveBeenCalledWith('team.quota', null);
    connection.scenarios.restWorkers();
    await waitFor(() =>
      expect(screen.getAllByRole('listitem').map((item) => item.textContent)).toEqual([
        'Research limited',
        'Personal nearly_full',
        'Work available',
      ]),
    );
    expect(call.mock.calls.filter(([method]) => method === 'team.quota')).toHaveLength(1);
    unmount();
    connection.dispose();
  });

  it('takes the whole list from the event, and reads it afresh after a snapshot', () => {
    const client = new QueryClient();
    client.setQueryData(queryKeys.teamQuota, []);
    applyEvent(client, { event: 'team.quota', data: [work] });
    expect(client.getQueryData(queryKeys.teamQuota)).toEqual([work]);
    applyEvent(client, { event: 'team.quota', data: [] });
    expect(client.getQueryData(queryKeys.teamQuota)).toEqual([]);
    const invalidate = vi.spyOn(client, 'invalidateQueries');
    applyEvent(client, { event: 'snapshot', data: sampleSnapshot() });
    expect(invalidate).toHaveBeenCalledWith({ queryKey: queryKeys.teamQuota });
  });
});
