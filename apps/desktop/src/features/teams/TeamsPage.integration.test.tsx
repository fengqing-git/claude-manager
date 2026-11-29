import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { HOME } from '@/ipc/mock/fixtures';
import { integrationIds } from '@/ipc/mock/teams/integrationSamples';
import { goalIds, teamIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

const FOLDER = `${HOME}/Developer/claude-manager`;

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

/** The page on the mock with phase 2's samples: merges, reviews, an escalation, three branches. */
function open(path: string, { isOld = false } = {}) {
  const { connection, teams } = teamsMock();
  teams.seedIntegrationSamples();
  dispose = connection.dispose;
  const real = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  if (isOld) {
    call.mockImplementation((method, params) =>
      method === 'teams.integrations'
        ? Promise.reject(
            new DaemonError(apiError('invalid_request', 'unknown method "teams.integrations"')),
          )
        : real(method, params as never),
    );
  }
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams, call };
}

const strip = (branch: string) => screen.findByRole('region', { name: `${branch} 的整合狀態` });

describe('a goal’s integration branch under its head', () => {
  it('says how much is merged and what stops it, with its checks and queue below', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${integrationIds.goal}`);
    const line = await strip(`cm/goal/${integrationIds.goal}`);
    expect(line).toHaveTextContent('已合 1／5');
    expect(within(line).getByRole('status')).toHaveTextContent(
      '「多視窗的 IPC 通道」合併時衝突，等「Integrate "多視窗的 IPC 通道"」解決',
    );
    const merge = within(line).getByRole('button', { name: '合併到 main' });
    expect(merge).toBeInTheDocument();
    await view.user.click(within(line).getByRole('button', { name: '顯示詳情' }));
    expect(await within(line).findByText('合併順序')).toBeInTheDocument();
    expect(within(line).getByRole('button', { name: '視窗狀態存進資料庫' })).toBeInTheDocument();
    expect(within(line).getByText('衝突 2 個檔案')).toBeInTheDocument();
    expect(
      within(line).getByRole('button', { name: '再合併一次「多視窗的 IPC 通道」' }),
    ).toBeInTheDocument();
    expect(within(line).getByText('只合到這台電腦上的 main，不會推送。')).toBeInTheDocument();
    // The conversation has the line where the merge stopped.
    expect(
      await screen.findByText(/^「多視窗的 IPC 通道」合併時衝突，Claude Manager 派人處理 · /),
    ).toBeInTheDocument();
  });

  it('lands a branch whose final checks passed, then says so quietly', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${goalIds.release}`);
    const line = await strip(`cm/goal/${goalIds.release}`);
    expect(within(line).getByRole('status')).toHaveTextContent('總驗收通過，可以合到 main');
    await view.user.click(within(line).getByRole('button', { name: '合併到 main' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.landGoal', {
        goal: goalIds.release,
        repository: FOLDER,
      }),
    );
    await waitFor(() =>
      expect(within(line).getByRole('status')).toHaveTextContent(/^已合到 main（快轉）/),
    );
    expect(within(line).queryByRole('button', { name: '合併到 main' })).toBeNull();
  });

  it('asks once before landing early, and says plainly why a dirty folder was refused', async () => {
    const view = open(`/team?team=${teamIds.app}&goal=${goalIds.signing}`);
    view.teams.integrationMock().setFolder(FOLDER, { dirty: ['src/a.ts', 'src/b.ts'] });
    const line = await strip(`cm/goal/${goalIds.signing}`);
    expect(within(line).getByRole('status')).toHaveTextContent('總驗收沒過：e2e');
    await view.user.click(within(line).getByRole('button', { name: '合併到 main' }));
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('總驗收還沒通過，仍要合併嗎？');
    expect(dialog).toHaveTextContent('最近一次總驗收沒過。合併後，main 會帶著沒過的地方。');
    await view.user.click(within(dialog).getByRole('button', { name: '仍要合併' }));
    const refusal = await within(line).findByRole('alert');
    expect(refusal).toHaveTextContent('資料夾有 2 個檔案還沒提交，先提交或收起來再合併。');
    expect(refusal).toHaveTextContent('src/a.ts');
    await view.user.click(within(refusal).getByRole('button', { name: '知道了' }));
    await waitFor(() => expect(within(line).queryByRole('alert')).toBeNull());
  });

  it('shows nothing from a daemon that predates integration branches', async () => {
    open(`/team?team=${teamIds.app}&goal=${goalIds.release}`, { isOld: true });
    await screen.findByRole('heading', { name: '0.1.47 發布前檢查' });
    await waitFor(() => expect(screen.queryByText(/的整合狀態$/)).toBeNull());
    expect(screen.queryByRole('button', { name: '合併到 main' })).toBeNull();
  });
});

describe('tasks with merges, reviews and escalations', () => {
  it('carry their marks on the board', async () => {
    open(`/team?team=${teamIds.app}&tab=tasks`);
    expect(await screen.findByText('衝突 2 個檔案')).toBeInTheDocument();
    expect(screen.getByText('交叉審查中 · 第 2 輪')).toBeInTheDocument();
    expect(screen.getByText('已升級 · 第 2 級')).toBeInTheDocument();
    expect(await screen.findByText('整合「多視窗的 IPC 通道」')).toBeInTheDocument();
    expect(screen.getByText('審查「視窗選單與快捷鍵」')).toBeInTheDocument();
  });

  it('show a stopped merge with its files, the task resolving it, and 再合併一次', async () => {
    const view = open(`/team?team=${teamIds.app}&tab=tasks&job=${integrationIds.conflicted}`);
    const block = await screen.findByRole('region', { name: '合併與審查' });
    expect(block).toHaveTextContent(`合進 cm/goal/${integrationIds.goal} 時有 2 個檔案衝突`);
    expect(block).toHaveTextContent('crates/cm-desktop/src/window/mod.rs');
    expect(
      within(block).getByRole('button', { name: /^由「Integrate "多視窗的 IPC 通道"」處理/ }),
    ).toBeInTheDocument();
    expect(block).toHaveTextContent('Claude Code（本機） · 第 1 輪');
    // Its 經過 has the review and where the merge stopped.
    expect(await screen.findByText('交叉審查通過（第 1 輪）')).toBeInTheDocument();
    expect(screen.getByText('合併時衝突（2 個檔案）')).toBeInTheDocument();
    await view.user.click(within(block).getByRole('button', { name: '再合併一次' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.retryMerge', {
        job: integrationIds.conflicted,
      }),
    );
    await waitFor(() =>
      expect(block).toHaveTextContent(`排隊等合進 cm/goal/${integrationIds.goal}`),
    );
  });

  it('show the cross review in its round with the reviewer’s findings', async () => {
    open(`/team?team=${teamIds.app}&tab=tasks&job=${integrationIds.reviewed}`);
    const block = await screen.findByRole('region', { name: '合併與審查' });
    expect(block).toHaveTextContent('Codex · 第 2 輪');
    expect(block).toHaveTextContent('審查中');
    expect(await within(block).findByText('第 1 輪的意見')).toBeInTheDocument();
    expect(block).toHaveTextContent('⌘⇧N 和現有的「新目標」快捷鍵衝突。');
    expect(block).toHaveTextContent('apps/desktop/src/app/shortcuts.ts:118');
  });

  it('say who took an escalated task over', async () => {
    open(`/team?team=${teamIds.app}&tab=tasks&job=${integrationIds.escalated}`);
    const block = await screen.findByRole('region', { name: '合併與審查' });
    expect(block).toHaveTextContent('第 2 級：Work 被退回兩次，改由 Research 接手');
  });

  it('say Claude Manager handed its own tasks out, and what they resolve', async () => {
    const view = open(`/team?team=${teamIds.app}&tab=tasks&job=${integrationIds.integrating}`);
    expect(await screen.findByText(/^Claude Manager 派出 · /)).toBeInTheDocument();
    const block = await screen.findByRole('region', { name: '合併與審查' });
    expect(block).toHaveTextContent(
      '這是整合任務：「多視窗的 IPC 通道」合併時有檔案衝突，由它解開。',
    );
    await view.user.click(
      within(block).getByRole('button', { name: /^打開「多視窗的 IPC 通道」/ }),
    );
    expect(await screen.findByRole('heading', { name: '多視窗的 IPC 通道' })).toBeInTheDocument();
  });
});
