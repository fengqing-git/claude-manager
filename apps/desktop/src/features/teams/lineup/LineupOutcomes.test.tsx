import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { latestMockTeams } from '@/ipc/mock/teams';
import { teamIds } from '@/ipc/mock/teams/samples';
import { useTeam } from '@/ipc/teamsQueries';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LineupTab } from './LineupTab';

function Live() {
  const { data } = useTeam(teamIds.app);
  return data ? <LineupTab team={data} /> : null;
}

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

/** 陣容 on the mock with phase 3's records; `isOld`: a daemon that keeps none. */
async function setup({ isOld = false } = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  dispose = connection.dispose;
  latestMockTeams()?.seedLearningSamples();
  const real = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  if (isOld) {
    call.mockImplementation((method, params) =>
      method === 'teams.outcomes'
        ? Promise.reject(new DaemonError(apiError('invalid_request', 'unknown method')))
        : real(method, params as never),
    );
  }
  const view = renderWithProviders(<Live />, { connection, path: '/team?tab=lineup' });
  await screen.findByRole('region', { name: '監工' });
  return { ...view, call };
}

const card = (role: string, name: string) =>
  within(screen.getByRole('region', { name: role }))
    .getAllByRole('button')
    .find(
      (button) =>
        button.dataset.seat !== undefined &&
        button.getAttribute('aria-label')?.startsWith(`${name}，`),
    ) as HTMLElement;

describe('a member’s record in its popover', () => {
  it('lists each kind it did, with what dispatch makes of it', async () => {
    const view = await setup();
    await view.user.click(card('測試', 'Gemini'));
    const popover = await screen.findByRole('dialog', { name: 'Gemini 在「測試」的設定' });
    const section = await within(popover).findByRole('region', { name: '成績' });
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.outcomes', { team: teamIds.app }),
    );
    const list = await within(section).findByRole('list', { name: 'Gemini 的成績' });
    const items = within(list).getAllByRole('listitem');
    expect(items.map((item) => item.textContent)).toEqual([
      '雜務9 個任務一次通過 100% · 平均 1 輪 · 每個約 6 分鐘',
      '測試成績夠好，也算能做6 個任務一次通過 83% · 平均 1.2 輪 · 每個約 18 分鐘',
    ]);
    expect(section).toHaveTextContent('越近的任務算得越重');
  });

  it('says a kind with too few tasks is not counted yet', async () => {
    const view = await setup();
    await view.user.click(card('調研', 'Codex'));
    const popover = await screen.findByRole('dialog', { name: 'Codex 在「調研」的設定' });
    const section = await within(popover).findByRole('region', { name: '成績' });
    expect(await within(section).findByText('還不到 3 個任務，先不算')).toBeInTheDocument();
    expect(section).toHaveTextContent('演算法');
  });

  it('groups a member’s record by the model class it ran on', async () => {
    const view = await setup();
    await view.user.click(card('運維', 'Research'));
    const popover = await screen.findByRole('dialog', { name: 'Research 在「運維」的設定' });
    const section = await within(popover).findByRole('region', { name: '成績' });
    expect(
      await within(section).findByRole('list', { name: 'Research 的成績 · Claude Opus' }),
    ).toHaveTextContent('後端');
    expect(
      within(section).getByRole('list', { name: 'Research 的成績 · Claude Sonnet' }),
    ).toHaveTextContent('文件3 個任務');
  });

  it('says so when a member has none yet, and shows nothing from an older daemon', async () => {
    const view = await setup();
    await view.user.click(card('程式設計', 'Client A'));
    const popover = await screen.findByRole('dialog', { name: 'Client A 在「程式設計」的設定' });
    expect(
      await within(popover).findByText('還沒有成績：驗收通過或被換手的任務會記在這裡。'),
    ).toBeInTheDocument();
    dispose?.();
    dispose = null;
    view.unmount();
    const older = await setup({ isOld: true });
    await older.user.click(card('測試', 'Gemini'));
    const popover2 = await screen.findByRole('dialog', { name: 'Gemini 在「測試」的設定' });
    await waitFor(() =>
      expect(older.call).toHaveBeenCalledWith('teams.outcomes', { team: teamIds.app }),
    );
    await waitFor(() =>
      expect(within(popover2).queryByRole('region', { name: '成績' })).toBeNull(),
    );
  });
});
