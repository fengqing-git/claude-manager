import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import { keepLastPlace, lastPlace } from '@/app/lastPlace';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { nextVersion } from '@/ipc/mock/updates';
import { renderWithProviders } from '@/test/renderWithProviders';
import { resetUpdateBanner, UpdateBanner } from './UpdateBanner';

afterEach(() => resetUpdateBanner());

const NEXT = nextVersion(__APP_VERSION__);

async function quietConnection() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('update.status', null);
  return connection;
}

function OpenSheet() {
  const dialogs = useDialogs();
  return (
    <button type="button" onClick={() => dialogs.open({ kind: 'update' })}>
      open
    </button>
  );
}

describe('the update sheet', () => {
  it('shows the notes, downloads, and installs after saying which accounts stop', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('available');
    const installUpdate = vi.spyOn(connection.host, 'installUpdate');
    const { user, unmount } = renderWithProviders(<OpenSheet />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));

    const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });
    expect(sheet).toHaveTextContent('帳號總覽的狀態更新得更快');
    expect(sheet).toHaveTextContent(`目前是 ${__APP_VERSION__}`);
    expect(sheet).toHaveTextContent(/48(\.\d)? MB · \d{4}年/);

    await user.click(within(sheet).getByRole('button', { name: '更新' }));
    const install = await within(sheet).findByRole('button', { name: '安裝並重新開啟' });
    await waitFor(() => expect(install).toBeEnabled());
    await user.click(install);

    // The mock starts with Work and Personal running, and Client A starting.
    const confirm = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });
    expect(confirm).toHaveTextContent('3 個執行中的帳號會停止');
    expect(within(confirm).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(confirm).getByRole('button', { name: '安裝並重新開啟' }));
    await waitFor(() => expect(installUpdate).toHaveBeenCalledTimes(1));
    // Back as the new version, nothing is left to show.
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    unmount();
  });

  it('keeps the place on screen for the new version, just moved to as it is', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('ready');
    let kept: ReturnType<typeof lastPlace> = null;
    const installUpdate = vi
      .spyOn(connection.host, 'installUpdate')
      .mockImplementation(async () => {
        kept = lastPlace();
      });
    const { user, unmount } = renderWithProviders(<OpenSheet />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });
    const install = within(sheet).getByRole('button', { name: '安裝並重新開啟' });
    await waitFor(() => expect(install).toBeEnabled());
    await user.click(install);
    const confirm = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });

    keepLastPlace({ account: 'a-1', tab: 'tab-1' });
    expect(lastPlace()).toBeNull();
    await user.click(within(confirm).getByRole('button', { name: '安裝並重新開啟' }));
    await waitFor(() => expect(installUpdate).toHaveBeenCalledTimes(1));
    expect(kept).toEqual({ account: 'a-1', tab: 'tab-1' });
    unmount();
  });

  it('explains a failed install and offers it again', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('installFails');
    await connection.client.call('instance.stopAll', { force: true });
    const { user, unmount } = renderWithProviders(<OpenSheet />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });

    // Nothing runs, so there is nothing to ask.
    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));
    expect(await within(sheet).findByText('無法更新 Claude Manager')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('新版本的簽章檢查沒有通過');
    expect(screen.queryByRole('alertdialog')).toBeNull();
    expect(within(sheet).getByRole('button', { name: '安裝並重新開啟' })).toBeEnabled();
    unmount();
  });
});

describe('installing on Windows', () => {
  async function readySheet() {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('ready');
    await connection.client.call('instance.stopAll', { force: true });
    const rendered = renderWithProviders(<OpenSheet />, { connection });
    await rendered.user.click(await screen.findByRole('button', { name: 'open' }));
    const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });
    return { ...rendered, connection, sheet };
  }

  it('says what happens before the app quits, the administrator prompt included', async () => {
    const { connection, sheet, user, unmount } = await readySheet();
    vi.spyOn(connection.host, 'installUpdate').mockImplementation(() => new Promise(() => {}));
    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));

    act(() => connection.host.simulateInstallStage('preparing'));
    expect(await within(sheet).findByText('正在準備更新…')).toBeInTheDocument();
    act(() => connection.host.simulateInstallStage('elevating'));
    expect(await within(sheet).findByText('正在啟動安裝程式…')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('Windows 詢問是否允許變更時，請選「是」。');
    act(() => connection.host.simulateInstallStage('stopping'));
    expect(await within(sheet).findByText('正在停止帳號…')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('更新完成後自動重新開啟');
    unmount();
  });

  it('says when a patch stages its files and when the whole update downloads instead', async () => {
    const { connection, sheet, user, unmount } = await readySheet();
    vi.spyOn(connection.host, 'installUpdate').mockImplementation(() => new Promise(() => {}));
    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));
    act(() => connection.host.simulateInstallStage('applying'));
    expect(await within(sheet).findByText('正在準備新版本的檔案…')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('只下載了變動的部分');
    act(() => connection.host.simulateInstallStage('downloadingWhole'));
    expect(await within(sheet).findByText('正在下載完整的更新…')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('原本的版本沒有變動');
    unmount();
  });

  it('says when the app won’t reopen by itself', async () => {
    const { connection, sheet, user, unmount } = await readySheet();
    vi.spyOn(connection.host, 'installUpdate').mockImplementation(() => new Promise(() => {}));
    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));
    act(() => connection.host.simulateInstallStage('stoppingWithoutReopen'));
    expect(await within(sheet).findByText('正在停止帳號…')).toBeInTheDocument();
    expect(sheet).toHaveTextContent(
      '這次 Claude Manager 無法自動重新開啟，更新完成後請自己再開啟它。',
    );
    expect(sheet).not.toHaveTextContent('更新完成後自動重新開啟');
    unmount();
  });

  it('explains a declined administrator prompt, with nothing changed', async () => {
    const { connection, sheet, user, unmount } = await readySheet();
    vi.spyOn(connection.host, 'installUpdate').mockImplementation(async () => {
      connection.host.simulateInstallStage('elevating');
      throw new DaemonError(
        apiError('update_failed', 'the update failed: administrator rights were not granted', {
          detail: 'administrator rights were not granted',
          reason: 'elevation_declined',
        }),
      );
    });
    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));
    expect(await within(sheet).findByText('沒有取得系統管理員權限')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('一切維持原狀');
    expect(within(sheet).queryByText('正在啟動安裝程式…')).toBeNull();
    expect(within(sheet).getByRole('button', { name: '安裝並重新開啟' })).toBeEnabled();
    unmount();
  });
});

describe('an app that runs from a read-only place', () => {
  it('can’t install, keeps the accounts running, and offers moving it', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    const { user, unmount } = renderWithProviders(<OpenSheet />, { connection });
    await user.click(await screen.findByRole('button', { name: 'open' }));
    const sheet = await screen.findByRole('dialog', { name: `新版本 ${NEXT}` });

    await user.click(within(sheet).getByRole('button', { name: '安裝並重新開啟' }));
    const confirm = await screen.findByRole('alertdialog', { name: '要安裝並重新開啟嗎？' });
    await user.click(within(confirm).getByRole('button', { name: '安裝並重新開啟' }));
    expect(await within(sheet).findByText('Claude Manager 目前無法自動更新')).toBeInTheDocument();
    expect(sheet).toHaveTextContent('拖到「應用程式」資料夾');
    const instances = await connection.client.call('instance.list', null);
    expect(instances.filter((view) => view.status.state.kind === 'running')).toHaveLength(2);

    expect(within(sheet).getByRole('button', { name: '在 Finder 中顯示' })).toBeInTheDocument();
    const moveButton = within(sheet).getByRole('button', { name: '移到應用程式資料夾並重新開啟…' });
    expect(moveButton).toHaveAttribute('data-variant', 'primary');
    expect(within(sheet).getByRole('button', { name: '安裝並重新開啟' })).toHaveAttribute(
      'data-variant',
      'secondary',
    );
    await user.click(moveButton);
    const move = await screen.findByRole('alertdialog', {
      name: '要把 Claude Manager 移到「應用程式」資料夾嗎？',
    });
    expect(move).toHaveTextContent('3 個執行中的帳號會停止');
    unmount();
  });
});

describe('the update banner', () => {
  it('says a newer version is available, opens the sheet, and can be closed', async () => {
    const connection = await quietConnection();
    const { user, unmount } = renderWithProviders(<UpdateBanner />, { connection });
    expect(screen.queryByText(/新版本/)).toBeNull();

    connection.scenarios.appUpdate('available');
    expect(await screen.findByText(`新版本 ${NEXT} 可用`)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '更新…' }));
    expect(await screen.findByRole('dialog', { name: `新版本 ${NEXT}` })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '稍後' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(screen.queryByText(`新版本 ${NEXT} 可用`)).toBeNull();
    unmount();
  });

  it('follows the download', async () => {
    const connection = await quietConnection();
    const { unmount } = renderWithProviders(<UpdateBanner />, { connection });
    connection.scenarios.appUpdate('ready');
    expect(await screen.findByText(`新版本 ${NEXT} 已下載`)).toBeInTheDocument();
    unmount();
  });
});
