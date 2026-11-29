import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { MainWindowLayout } from '@/app/MainWindowLayout';
import { createMockConnection } from '@/ipc/mock';
import { nextVersion } from '@/ipc/mock/updates';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RELEASES_PAGE } from './ReleasesPageButton';
import { UpdateSettingsRow } from './UpdateSettingsRow';

const NEXT = nextVersion(__APP_VERSION__);

async function quietConnection() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('update.status', null);
  return connection;
}

describe('a required update', () => {
  it('takes the whole window until it is installed; quitting stays possible', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('required');
    const { user, unmount } = renderWithProviders(<MainWindowLayout />, { connection });

    const title = await screen.findByRole('heading', { level: 1, name: '需要更新 Claude Manager' });
    expect(title).toBeInTheDocument();
    expect(screen.getByText(`目前是 ${__APP_VERSION__}，至少需要 ${NEXT}`)).toBeInTheDocument();
    expect(screen.getByText(`新版本 ${NEXT}`)).toBeInTheDocument();

    // Quitting asks about the running accounts, as ⌘Q does.
    await user.click(screen.getByRole('button', { name: '結束' }));
    const quit = await screen.findByRole('alertdialog');
    await user.click(within(quit).getByRole('button', { name: '取消' }));

    await user.click(screen.getByRole('button', { name: '更新' }));
    const install = await screen.findByRole('button', { name: '安裝並重新開啟' });
    await waitFor(() => expect(install).toBeEnabled());
    await user.click(install);
    const confirm = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });
    await user.click(within(confirm).getByRole('button', { name: '安裝並重新開啟' }));
    await waitFor(() =>
      expect(screen.queryByRole('heading', { name: '需要更新 Claude Manager' })).toBeNull(),
    );
    unmount();
  });

  it('points to the downloads page while no newer version can be found', async () => {
    const connection = await quietConnection();
    const external = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    connection.scenarios.appUpdate('requiredCheckFailed');
    const { user, unmount } = renderWithProviders(<MainWindowLayout />, { connection });

    await screen.findByRole('heading', { level: 1, name: '需要更新 Claude Manager' });
    expect(screen.getByRole('status')).toHaveTextContent(
      '現在無法確認新版本，請稍後再檢查，或到下載頁面手動下載。',
    );
    await user.click(screen.getByRole('button', { name: '前往下載頁面' }));
    expect(external).toHaveBeenCalledWith(RELEASES_PAGE);
    expect(screen.getByRole('button', { name: '檢查更新' })).toBeEnabled();
    unmount();
  });
});

describe('the update row in settings', () => {
  it('checks for updates, then offers a newer version', async () => {
    const connection = await quietConnection();
    const { user, unmount } = renderWithProviders(<UpdateSettingsRow />, { connection });
    expect(await screen.findByText('2 小時前檢查')).toBeInTheDocument();
    expect(screen.getByText('已是最新版本')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '檢查更新' }));
    expect(await screen.findByText('剛剛檢查')).toBeInTheDocument();
    expect(screen.getByText('已是最新版本')).toBeInTheDocument();

    connection.scenarios.appUpdate('available');
    expect(await screen.findByText(`${NEXT} 可用`)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更新…' }));
    expect(await screen.findByRole('dialog', { name: `新版本 ${NEXT}` })).toBeInTheDocument();
    unmount();
  });

  it('says quietly that it could not check, and where to get the app by hand', async () => {
    const connection = await quietConnection();
    const external = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    connection.scenarios.appUpdate('checkFailed');
    const { user, unmount } = renderWithProviders(<UpdateSettingsRow />, { connection });

    const primary = await screen.findByText('無法檢查更新');
    expect(primary).not.toHaveAttribute('data-tone');
    expect(screen.getByText('連不上 GitHub，請稍後再試')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '前往下載頁面' }));
    expect(external).toHaveBeenCalledWith(RELEASES_PAGE);

    // Checking again works once GitHub answers.
    await user.click(screen.getByRole('button', { name: '檢查更新' }));
    expect(await screen.findByText('已是最新版本')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '前往下載頁面' })).toBeNull();
    unmount();
  });
});
