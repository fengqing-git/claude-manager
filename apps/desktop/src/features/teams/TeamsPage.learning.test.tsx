import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { integrationIds } from '@/ipc/mock/teams/integrationSamples';
import { learningIds } from '@/ipc/mock/teams/learningSamples';
import { teamIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

/** The page on the mock with phase 2's and 3's samples; `isOld`: a daemon from before them. */
function open(path: string, { isOld = false } = {}) {
  const { connection, teams } = teamsMock();
  teams.seedIntegrationSamples();
  teams.seedLearningSamples();
  dispose = connection.dispose;
  const real = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  if (isOld) {
    call.mockImplementation((method, params) =>
      method === 'teams.goalMatrices' || method === 'teams.outcomes'
        ? Promise.reject(new DaemonError(apiError('invalid_request', `unknown method "${method}"`)))
        : real(method, params as never),
    );
  }
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams, call, real };
}

const matrixRegion = () => screen.findByRole('region', { name: '「檔案監看跨平台」的驗收矩陣' });

describe('a goal’s acceptance matrix beside its branch', () => {
  it('says how its cells stand and that 監工 set it, and opens to a table', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`);
    const region = await matrixRegion();
    expect(within(region).getByRole('status')).toHaveTextContent('4／6 通過，1 格沒過、1 格是舊的');
    expect(within(region).getByText('監工設定')).toBeInTheDocument();
    await view.user.click(within(region).getByRole('button', { name: '顯示驗收矩陣' }));
    const table = await within(region).findByRole('table');
    expect(
      within(table)
        .getAllByRole('columnheader')
        .map((one) => one.textContent),
    ).toEqual(['驗收', 'Linux', 'Mac']);
    expect(
      within(table)
        .getAllByRole('rowheader')
        .map((one) => one.textContent),
    ).toEqual([
      'Lint 與型別檢查lint',
      '單元測試unit',
      'Mac 版建置mac-build',
      expect.stringMatching(/^專案的總驗收/),
      '端對端測試e2e',
    ]);
    expect(
      within(table).getByRole('button', { name: 'Mac，Lint 與型別檢查：通過，是舊的結果' }),
    ).toHaveTextContent('通過舊的');
    expect(within(table).getByText('不在 Linux 跑')).toBeInTheDocument();
    expect(
      within(table).getByRole('button', { name: 'Linux，端對端測試：通過' }),
    ).toBeInTheDocument();
  });

  it('opens a cell’s run: how it ended, its output and the task fixing it', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`);
    const region = await matrixRegion();
    await view.user.click(within(region).getByRole('button', { name: '顯示驗收矩陣' }));
    const cell = await within(region).findByRole('button', { name: 'Mac，單元測試：沒過' });
    await view.user.click(cell);
    expect(cell).toHaveAttribute('aria-expanded', 'true');
    const detail = await within(region).findByRole('region', { name: 'Mac，單元測試 的結果' });
    expect(detail).toHaveTextContent('沒過 · 結束碼 101');
    expect(detail).toHaveTextContent('3 events for one burst');
    await view.user.click(
      within(detail).getByRole('button', { name: '由「Fix the final check "unit" on mac」處理' }),
    );
    expect(
      await screen.findByRole('heading', { name: 'Fix the final check "unit" on mac' }),
    ).toBeInTheDocument();
  });

  it('leaves the final checks to the matrix, and names the fix by the check’s own task', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`);
    const line = await screen.findByRole('region', {
      name: `cm/goal/${learningIds.goal} 的整合狀態`,
    });
    expect(within(line).getByRole('status')).toHaveTextContent(
      '總驗收沒過：單元測試，已派出「Fix the final check "unit" on mac」',
    );
    await view.user.click(within(line).getByRole('button', { name: '顯示詳情' }));
    expect(await within(line).findByText('合併順序')).toBeInTheDocument();
    expect(within(line).queryByText('總驗收')).toBeNull();
  });

  it('says a goal without one runs the project’s final checks, with 設定', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${integrationIds.goal}`);
    const line = await screen.findByRole('region', {
      name: `cm/goal/${integrationIds.goal} 的整合狀態`,
    });
    await view.user.click(within(line).getByRole('button', { name: '顯示詳情' }));
    expect(
      await within(line).findByText('沒有驗收矩陣：最後總驗收跑專案的總驗收。'),
    ).toBeInTheDocument();
    await view.user.click(
      within(line).getByRole('button', { name: '設定「桌面版多視窗」的驗收矩陣' }),
    );
    const sheet = await screen.findByRole('dialog', { name: '驗收矩陣' });
    expect(
      within(sheet).getByRole('checkbox', { name: '在 Mac 跑「單元測試」' }),
    ).not.toBeChecked();
  });

  it('is set in a grid of the project’s checks, each only where it may run', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`);
    const region = await matrixRegion();
    await view.user.click(
      within(region).getByRole('button', { name: '設定「檔案監看跨平台」的驗收矩陣' }),
    );
    const sheet = await screen.findByRole('dialog', { name: '驗收矩陣' });
    expect(sheet).toHaveTextContent('這些格子是監工依任務的平台設定的。');
    expect(
      within(sheet).getByRole('checkbox', { name: '在 Mac 跑「Lint 與型別檢查」' }),
    ).toBeChecked();
    // Its own platform only; the project's final check runs where it says regardless.
    expect(within(sheet).queryByRole('checkbox', { name: '在 Linux 跑「Mac 版建置」' })).toBeNull();
    expect(within(sheet).getByText('只在 Mac 跑')).toBeInTheDocument();
    expect(within(sheet).getByText('專案的總驗收，一定會在 Linux 跑')).toBeInTheDocument();
    expect(within(sheet).getByText('已選 5 格，最多 16 格')).toBeInTheDocument();
    const save = within(sheet).getByRole('button', { name: '儲存' });
    expect(save).toBeDisabled();
    await view.user.click(
      within(sheet).getByRole('checkbox', { name: '在 Mac 跑「Lint 與型別檢查」' }),
    );
    await view.user.click(within(sheet).getByRole('checkbox', { name: '在 Linux 跑「default」' }));
    await view.user.click(save);
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setGoalMatrix', {
        goal: learningIds.goal,
        cells: [
          { platform: 'linux', check: 'lint' },
          { platform: 'linux', check: 'unit' },
          { platform: 'mac', check: 'unit' },
          { platform: 'mac', check: 'mac-build' },
          { platform: 'linux', check: 'default' },
        ],
      }),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '驗收矩陣' })).toBeNull());
    // The person set it now, and its results were cleared.
    expect(within(region).queryByText('監工設定')).toBeNull();
    await waitFor(() => expect(within(region).getByRole('status')).toHaveTextContent('還沒跑過'));
  });

  it('marks the spot the daemon refused, saying why in plain words', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`);
    view.call.mockImplementation((method, params) =>
      method === 'teams.setGoalMatrix'
        ? Promise.reject(
            new DaemonError(
              apiError('invalid_request', 'cell 2: this computer cannot run checks on mac', {
                field: 'cells',
                reason: 'platform_unavailable',
                index: '1',
              }),
            ),
          )
        : view.real(method, params as never),
    );
    const region = await matrixRegion();
    await view.user.click(
      within(region).getByRole('button', { name: '設定「檔案監看跨平台」的驗收矩陣' }),
    );
    const sheet = await screen.findByRole('dialog', { name: '驗收矩陣' });
    await view.user.click(within(sheet).getByRole('checkbox', { name: '在 Linux 跑「單元測試」' }));
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    expect(await within(sheet).findByRole('alert')).toHaveTextContent(
      '這台電腦跑不了 Mac 的驗收。',
    );
    expect(
      within(sheet).getByRole('checkbox', { name: '在 Mac 跑「Lint 與型別檢查」' }),
    ).toHaveAttribute('aria-invalid', 'true');
  });

  it('says quietly that this computer does not run a final check meant for another', async () => {
    const { connection, teams } = teamsMock();
    teams.seedIntegrationSamples();
    teams.seedLearningSamples();
    dispose = connection.dispose;
    const [project] = await connection.client.call('teams.projects', { team: teamIds.app });
    await connection.client.call('teams.setProject', {
      team: teamIds.app,
      folder: project?.folder ?? '',
      checks: [
        ...(project?.checks ?? []),
        {
          id: 'installer',
          name: 'Windows 安裝程式',
          command: 'just installer',
          timeoutMinutes: 30,
          platform: 'windows',
          when: ['final'],
        },
      ],
    });
    const view = renderWithProviders(<TeamsPage />, {
      path: `/team?team=${teamIds.app}&goal=${learningIds.goal}`,
      route: '/team',
      connection,
    });
    const region = await matrixRegion();
    await view.user.click(within(region).getByRole('button', { name: '顯示驗收矩陣' }));
    const table = await within(region).findByRole('table');
    const row = await within(table).findByRole('row', { name: /^Windows 安裝程式/ });
    expect(row).toHaveTextContent('這台電腦不跑');
    expect(within(row).queryByRole('button')).toBeNull();
    expect(within(table).queryByRole('columnheader', { name: 'Windows' })).toBeNull();
    // It never counts: the cells stand as they did.
    expect(within(region).getByRole('status')).toHaveTextContent('4／6 通過，1 格沒過、1 格是舊的');
  });

  it('shows nothing of matrices from a daemon that predates them', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`, { isOld: true });
    await screen.findByRole('heading', { name: '檔案監看跨平台' });
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.goalMatrices', { team: teamIds.app }),
    );
    expect(screen.queryByRole('region', { name: '「檔案監看跨平台」的驗收矩陣' })).toBeNull();
    const line = await screen.findByRole('region', {
      name: `cm/goal/${learningIds.goal} 的整合狀態`,
    });
    await view.user.click(within(line).getByRole('button', { name: '顯示詳情' }));
    expect(within(line).queryByText(/沒有驗收矩陣/)).toBeNull();
  });
});

describe('a cross review that ended without a verdict', () => {
  it('says the reviewer gave none, and never that it asked for changes', async () => {
    open(`/team?team=${teamIds.app}&tab=tasks&job=${learningIds.dedupe}`);
    const block = await screen.findByRole('region', { name: '合併與審查' });
    expect(block).toHaveTextContent('Research · 第 1 輪');
    expect(await within(block).findByText('審查者沒有給結論')).toBeInTheDocument();
    expect(block).not.toHaveTextContent('要修改');
  });
});

describe('platform marks', () => {
  it('say where a task must work on its card, in its plan row and in its detail', async () => {
    const view = open(`/team?team=${teamIds.app}&tab=tasks`);
    const card = await screen.findByRole('button', { name: /^監看事件去重與合併，/ });
    expect(card).toHaveAccessibleDescription(/Linux 和 Mac 都要能用/);
    expect(screen.getAllByText('Linux＋Mac').length).toBeGreaterThan(0);
    await view.user.click(card);
    const block = await screen.findByRole('region', { name: '安排' });
    expect(block).toHaveTextContent('Linux＋Mac');
    expect(block).toHaveTextContent('演算法');
  });

  it('show in the plan 監工 handed out', async () => {
    open(`/team?team=${teamIds.app}&goal=${learningIds.goal}`);
    const row = await screen.findByRole('button', { name: /^Mac 用 FSEvents 監看資料夾/ });
    expect(row).toHaveAccessibleName(/要在 Mac 上能用/);
  });
});

describe('a task held by the team’s hours for the day', () => {
  it('says when it starts and leads to the budget', async () => {
    const view = open(`/team?team=${teamIds.work}&tab=tasks&job=${learningIds.deps}`);
    const block = await screen.findByRole('region', { name: '安排' });
    const wait = await within(block).findByRole('status');
    expect(wait).toHaveTextContent('今天的工作時數已用完，00:00 起再開始');
    await view.user.click(within(wait).getByRole('button', { name: '調整上限' }));
    const file = await screen.findByRole('dialog', { name: '團隊檔案' });
    expect(
      await within(file).findByText(/^每天最多讓任務工作.+（從午夜算起，同時跑的任務各算各的）/),
    ).toBeInTheDocument();
  });
});
