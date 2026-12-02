import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RELEASES_PAGE } from './ReleasesPageButton';
import { UpdateOutcomeBanner } from './UpdateOutcomeBanner';

function connectionTelling(
  outcome: Parameters<ReturnType<typeof createMockConnection>['host']['simulateUpdateOutcome']>[0],
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.host.simulateUpdateOutcome(outcome);
  return connection;
}

describe('the outcome of the last update', () => {
  it('says the app was updated, once', async () => {
    const connection = connectionTelling({ kind: 'updated', version: '0.1.32' });
    const { user, unmount } = renderWithProviders(<UpdateOutcomeBanner />, { connection });
    expect(await screen.findByText('已更新到 0.1.32')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(screen.queryByText('已更新到 0.1.32')).toBeNull();
    unmount();

    renderWithProviders(<UpdateOutcomeBanner />, { connection });
    await Promise.resolve();
    expect(screen.queryByText('已更新到 0.1.32')).toBeNull();
  });

  it('says why an update stopped and that nothing changed', async () => {
    const connection = connectionTelling({
      kind: 'failed',
      version: '0.1.32',
      stage: 'in_use',
      changed: false,
      detail: 'xray.exe, chrome.exe',
    });
    renderWithProviders(<UpdateOutcomeBanner />, { connection });
    expect(await screen.findByText('更新到 0.1.32 沒有完成')).toBeInTheDocument();
    const status = screen.getByRole('status');
    expect(status).toHaveTextContent(
      '還有程式在使用 Claude Manager 資料夾裡的檔案（xray.exe, chrome.exe）',
    );
    expect(status).toHaveTextContent('原本的版本沒有任何變動。');
  });

  it('does not claim the old version is intact once files changed', async () => {
    const connection = connectionTelling({
      kind: 'failed',
      version: '0.1.32',
      stage: 'runtime',
      changed: true,
      detail: 'D:\\Claude Manager\\installer\\runtime-install.log',
    });
    renderWithProviders(<UpdateOutcomeBanner />, { connection });
    const status = await screen.findByRole('status');
    expect(status).toHaveTextContent('新版本已安裝，但執行環境服務沒有設定成功');
    expect(status).toHaveTextContent('runtime-install.log');
    expect(status).not.toHaveTextContent('原本的版本沒有任何變動');
  });

  it('sends a broken installation to the downloads page', async () => {
    const connection = connectionTelling({
      kind: 'failed',
      version: '0.1.32',
      stage: 'verify',
      changed: false,
      detail: '',
    });
    const external = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    const { user } = renderWithProviders(<UpdateOutcomeBanner />, { connection });
    expect(await screen.findByRole('status')).toHaveTextContent(
      '目前安裝的檔案沒有通過驗證，請到下載頁面取得安裝程式重新安裝。',
    );
    await user.click(screen.getByRole('button', { name: '前往下載頁面' }));
    expect(external).toHaveBeenCalledWith(RELEASES_PAGE);
  });

  it('says a patch that did not fit left the installation as it was', async () => {
    const connection = connectionTelling({
      kind: 'failed',
      version: '0.1.56',
      stage: 'patch',
      changed: false,
      detail: 'cm-patch 1',
    });
    renderWithProviders(<UpdateOutcomeBanner />, { connection });
    const status = await screen.findByRole('status');
    expect(status).toHaveTextContent('再更新一次會改用完整的安裝程式');
    expect(status).toHaveTextContent('原本的版本沒有任何變動');
  });

  it('has a sentence for a stage it does not know', async () => {
    const connection = connectionTelling({
      kind: 'failed',
      version: '0.1.32',
      stage: 'something_new',
      changed: true,
      detail: '',
    });
    renderWithProviders(<UpdateOutcomeBanner />, { connection });
    expect(await screen.findByText('安裝程式沒有完成。')).toBeInTheDocument();
  });
});
