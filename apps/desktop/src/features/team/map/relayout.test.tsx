import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { overviewLayout } from './layout/orbitLayout';
import { MapTestPage } from './mapTestPage';

vi.mock('./layout/orbitLayout', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./layout/orbitLayout')>();
  return { ...actual, overviewLayout: vi.fn(actual.overviewLayout) };
});

describe('the task map on a busy day', () => {
  it('lays itself out again for a new state, but not for a new step', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { container, queryClient, user, unmount } = renderWithProviders(<MapTestPage />, {
      route: '/team',
      path: '/team?tab=map',
      connection,
    });
    await screen.findByRole('region', { name: 'Work 的任務地圖' });
    await waitFor(() =>
      expect(container.querySelector('g[data-node="task:t7k2a"]')).not.toBeNull(),
    );
    // Open the goal, so the list names the task's step and shows when it arrives.
    const outline = screen.getByRole('list', { name: '對話與它們的任務' });
    const goal = within(outline)
      .getAllByRole('button')
      .find((button) => button.textContent?.includes('2 個進行中')) as HTMLElement;
    await user.click(goal);
    const layouts = () => vi.mocked(overviewLayout).mock.calls.length;
    let tick = 0;
    const patch = (change: Partial<TeamJob>) =>
      act(async () => {
        queryClient.setQueryData<TeamJob[]>(queryKeys.teamJobs, (jobs) =>
          jobs?.map((job) =>
            // A later word on the task, as an event brings: the cache keeps the newest.
            job.id === 't7k2a'
              ? {
                  ...job,
                  ...change,
                  updatedAt: new Date(Date.parse(job.updatedAt) + ++tick * 1000).toISOString(),
                }
              : job,
          ),
        );
      });
    const before = layouts();
    await patch({ step: 'Edit src/login/another.ts' });
    await patch({ step: 'Bash pnpm test login' });
    await waitFor(() =>
      expect(within(outline).getByRole('button', { name: /pnpm test login/ })).toBeInTheDocument(),
    );
    expect(layouts()).toBe(before);
    await patch({ state: 'review' });
    await waitFor(() => expect(layouts()).toBeGreaterThan(before));
    unmount();
  });
});
