import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { Banners } from './Banners';
import { getUiPreferences, setUiPreferences } from './uiPreferences';

afterEach(() => {
  setUiPreferences({ dismissedAnnouncements: [] });
});

/** The banners, which a button takes away and brings back, as leaving the page and returning. */
function Remountable() {
  const [isShown, setShown] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setShown((shown) => !shown)}>
        remount
      </button>
      {isShown && <Banners />}
    </>
  );
}

async function quietConnection() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('auth.status', null);
  return connection;
}

describe('the background service banners', () => {
  it('says an update restarted the service and stopped accounts, until dismissed', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { user, unmount } = renderWithProviders(<Banners />, { connection });
    connection.scenarios.update();

    const updated = await screen.findByText(/Claude Manager 已更新/, undefined, { timeout: 4000 });
    expect(updated).toHaveTextContent('原本執行中的帳號都已停止');
    expect(screen.queryByText('正在重新連線到背景服務…')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '關閉' }));
    await waitFor(() =>
      expect(screen.queryByText(/Claude Manager 已更新/)).not.toBeInTheDocument(),
    );
    unmount();
    connection.dispose();
  });

  it('asks to allow the keychain instead of saying it reconnects, until it is allowed', async () => {
    const connection = await quietConnection();
    const { unmount } = renderWithProviders(<Banners />, { connection });
    await waitFor(() => expect(connection.client.connectionState()).toBe('connected'));
    expect(screen.queryByRole('status')).toBeNull();
    act(() => connection.scenarios.keychainPrompt(600));

    const banner = await screen.findByRole('status');
    expect(banner).toHaveTextContent(/^請允許 Claude Manager 使用鑰匙圈/);
    expect(
      within(banner).getByText(
        '在跳出的視窗輸入 Mac 登入密碼，按「永遠允許」。看不到視窗的話，它可能被其他視窗擋住，或在另一個桌面。',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText('正在重新連線到背景服務…')).toBeNull();
    expect(screen.queryByText('正在連線到背景服務…')).toBeNull();
    expect(within(banner).queryByRole('button')).toBeNull();

    await waitFor(() => expect(screen.queryByRole('status')).toBeNull(), { timeout: 2000 });
    expect(connection.client.connectionState()).toBe('connected');
    unmount();
  });
});

describe('announcements', () => {
  it('show until closed, and stay closed', async () => {
    const connection = await quietConnection();
    connection.scenarios.auth('announcements');
    const { user, unmount } = renderWithProviders(<Remountable />, { connection });
    const maintenance = await screen.findByText('伺服器維護');
    expect(maintenance.closest('[role="status"]')).toHaveTextContent(
      '10 月 25 日 02:00–03:00 暫停登入與註冊',
    );
    expect(screen.getByText('手機 App 更新')).toBeInTheDocument();

    const [close] = screen.getAllByRole('button', { name: '關閉' });
    if (!close) throw new Error('no close button');
    await user.click(close);
    await waitFor(() => expect(screen.queryByText('伺服器維護')).toBeNull());
    expect(screen.getByText('手機 App 更新')).toBeInTheDocument();
    expect(getUiPreferences().dismissedAnnouncements).toEqual(['maintenance-2026-10']);

    await user.click(screen.getByRole('button', { name: 'remount' }));
    await user.click(screen.getByRole('button', { name: 'remount' }));
    expect(await screen.findByText('手機 App 更新')).toBeInTheDocument();
    expect(screen.queryByText('伺服器維護')).toBeNull();
    unmount();
  });
});
