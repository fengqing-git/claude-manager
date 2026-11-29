import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { teamIds } from '@/ipc/mock/teams/samples';
import { useTeam } from '@/ipc/teamsQueries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LineupTab } from './LineupTab';

function Live() {
  const { data } = useTeam(teamIds.app);
  return data ? <LineupTab team={data} /> : null;
}

async function setup(prepare?: (connection: MockConnection) => Promise<void>) {
  const connection = createMockConnection({ live: false, latency: 0 });
  await prepare?.(connection);
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<Live />, { connection, path: '/team?tab=lineup' });
  await screen.findByRole('region', { name: '監工' });
  return { ...view, call };
}

const lane = (name: string) => screen.getByRole('region', { name });
const card = (role: string, name: string) =>
  within(lane(role))
    .getAllByRole('button')
    .find(
      (button) =>
        button.dataset.seat !== undefined &&
        button.getAttribute('aria-label')?.startsWith(`${name}，`),
    ) as HTMLElement;

describe('陣容 with dispatch', () => {
  it('tags each seat with what it is scored by, and each lane with the work it covers', async () => {
    await setup();
    await waitFor(() =>
      expect(card('調研', 'Codex')).toHaveAccessibleName(
        /，Codex，擅長演算法、效能、後端、系統，成本低，你調整過$/,
      ),
    );
    // 監工's seats lead the conversation: they carry no tag.
    expect(card('監工', 'Personal').getAttribute('aria-label')).not.toMatch(/擅長/);
    expect(
      within(lane('程式設計')).getByRole('button', { name: '編輯「程式設計」' }),
    ).toHaveAccessibleDescription('負責的工作：演算法、效能、後端、系統、前端、雜務、大量重複');
  });

  it('sets a member’s strengths and cost for every team, and puts them back', async () => {
    const view = await setup();
    await view.user.click(card('程式設計', 'Research'));
    const popover = await screen.findByRole('dialog', { name: 'Research 在「程式設計」的設定' });
    const strengths = within(popover).getByRole('group', { name: 'Research 擅長的工作' });
    expect(within(strengths).getByRole('button', { name: /^效能，第 1 個/ })).toBeVisible();
    await view.user.click(within(strengths).getByRole('button', { name: /^後端，第 3 個/ }));
    await view.user.click(await screen.findByRole('menuitem', { name: '移到最前面' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setProfile', {
        worker: { account: ids.research },
        strengths: ['backend', 'performance', 'systems'],
      }),
    );
    const cost = within(popover).getByRole('radiogroup', { name: 'Research 的成本' });
    await view.user.click(within(cost).getByRole('radio', { name: '成本中等' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setProfile', {
        worker: { account: ids.research },
        strengths: ['backend', 'performance', 'systems'],
        cost: 'medium',
      }),
    );
    const resets = within(popover).getAllByRole('button', { name: '回到預設' });
    expect(resets).toHaveLength(2);
    await view.user.click(resets[0] as HTMLElement);
    await waitFor(() =>
      expect(view.call).toHaveBeenLastCalledWith('teams.setProfile', {
        worker: { account: ids.research },
        cost: 'medium',
      }),
    );
    expect(await within(popover).findByText('預設照 Claude Opus')).toBeVisible();
  });

  it('estimates an agent’s usage from the limits it hit lately', async () => {
    const view = await setup();
    await view.user.click(card('調研', 'Codex'));
    const popover = await screen.findByRole('dialog', { name: 'Codex 在「調研」的設定' });
    expect(within(popover).getByText('最近 7 天碰到 2 次上限，估計剩 65%')).toBeVisible();
  });

  it('shows a daemon older than dispatch the defaults, not to be changed', async () => {
    const view = await setup(async (connection) => {
      const call = connection.client.call.bind(connection.client);
      connection.client.call = (async (method: string, params: unknown) => {
        if (method === 'teams.profiles') throw new Error('unknown method teams.profiles');
        return call(method as never, params as never);
      }) as typeof connection.client.call;
    });
    expect(card('程式設計', 'Research')).toHaveAccessibleName(
      /，Claude，擅長架構、介面設計、前端、審查、除錯，成本高$/,
    );
    await view.user.click(card('程式設計', 'Research'));
    const popover = await screen.findByRole('dialog', { name: 'Research 在「程式設計」的設定' });
    expect(
      within(popover).getByRole('button', { name: 'Research 擅長的工作：加入' }),
    ).toBeDisabled();
  });
});
