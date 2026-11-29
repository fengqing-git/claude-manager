import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from './TeamsPage';
import { teamsMock } from './teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string) {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

describe('the top bar', () => {
  it('switches the three modes by click and by arrow keys, and says what is under way', async () => {
    const { user, router } = open('/team');
    const modes = await screen.findByRole('tablist', { name: '協作模式' });
    const tabs = within(modes).getAllByRole('tab');
    expect(tabs.map((tab) => tab.textContent)).toEqual(['對話', '陣容', '任務']);
    expect(within(modes).getByRole('tab', { name: '對話' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    await user.click(within(modes).getByRole('tab', { name: '任務' }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'tasks' }));
    expect(await screen.findByRole('region', { name: '程式設計' })).toBeInTheDocument();
    await user.keyboard('{ArrowRight}');
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'chat' }));
    expect(within(modes).getByRole('tab', { name: '對話' })).toHaveFocus();
    expect(screen.getByText(/^\d+ 個任務進行中$/)).toBeInTheDocument();
  });

  it('opens the team file as a sheet over the mode, and closes it again', async () => {
    const { user, router } = open('/team?tab=tasks');
    const file = await screen.findByRole('button', { name: '團隊檔案' });
    expect(file).toHaveAttribute('aria-haspopup', 'dialog');
    expect(file).toHaveAttribute('aria-expanded', 'false');
    await user.click(file);
    expect(await screen.findByRole('dialog', { name: '團隊檔案' })).toBeInTheDocument();
    expect(router.state.location.search).toMatchObject({ tab: 'tasks', file: 'rules' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(router.state.location.search).not.toHaveProperty('file');
  });
});

describe('任務', () => {
  it('shows the board or the map, and opens a task in its sheet over either', async () => {
    const { user, router } = open('/team?tab=tasks');
    const views = await screen.findByRole('tablist', { name: '任務的檢視' });
    const testing = await screen.findByRole('region', { name: '測試' });
    await user.click(within(testing).getByRole('button', { name: /^桌面版捲動回歸測試/ }));
    const sheet = await screen.findByRole('dialog', { name: '任務：桌面版捲動回歸測試' });
    expect(
      within(sheet).getByRole('heading', { name: '桌面版捲動回歸測試', level: 2 }),
    ).toBeInTheDocument();
    await user.click(within(sheet).getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(router.state.location.search).not.toHaveProperty('job');
    await user.click(within(views).getByRole('tab', { name: '地圖' }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ view: 'map' }));
    expect(
      await screen.findByRole('region', { name: 'Claude Manager 開發 的任務地圖' }),
    ).toBeInTheDocument();
  });

  it('keeps an old link to a task over the board', async () => {
    open('/team?tab=board&job=tcd01');
    const sheet = await screen.findByRole('dialog', { name: '任務：依角色派工與換人續接' });
    expect(await within(sheet).findByRole('region', { name: '執行者' })).toBeInTheDocument();
    // The board it came over stays behind the sheet.
    expect(screen.getByRole('tab', { name: '看板', hidden: true })).toHaveAttribute(
      'aria-selected',
      'true',
    );
  });
});
