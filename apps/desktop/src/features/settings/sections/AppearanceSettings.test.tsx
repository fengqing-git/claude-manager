import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AppearanceSettings } from './AppearanceSettings';

describe('appearance settings', () => {
  it('shows the terminal preview and only the description that warns of a cost', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<AppearanceSettings />);

    expect(await screen.findByRole('figure', { name: '預覽' })).toBeVisible();
    expect(screen.getByRole('switch', { name: '降低透明度' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: '螢幕閱讀器支援' })).toBeInTheDocument();
    expect(screen.getByText('開啟後，大量輸出會稍慢')).toBeVisible();
    // No tips about shortcuts or system settings.
    expect(document.body.textContent).not.toMatch(/[⌘⌥⇧⌃]/);
    expect(document.body.textContent).not.toContain('系統設定');
    unmount();
  });

  it('recommends screen reader support while VoiceOver runs', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.host.isVoiceOverRunning = async () => true;
    const { unmount } = renderWithProviders(<AppearanceSettings />, { connection });

    expect(await screen.findByText('VoiceOver 正在執行，建議開啟')).toBeVisible();
    expect(screen.queryByText('開啟後，大量輸出會稍慢')).toBeNull();
    unmount();
  });

  it('never speaks of Mac things on Windows', async () => {
    pretendPlatform('windows');
    const first = renderWithProviders(<AppearanceSettings />);
    expect(await screen.findByText('開啟後，大量輸出會稍慢')).toBeVisible();
    const text = document.body.textContent;
    expect(text).not.toMatch(/[⌘⌥⇧⌃]/);
    expect(text).not.toContain('VoiceOver');
    expect(text).not.toContain('Mac');
    first.unmount();

    const second = renderWithProviders(<AppearanceSettings />, { language: 'en' });
    expect(await screen.findByText('Large output gets a little slower')).toBeVisible();
    expect(document.body.textContent).not.toContain('VoiceOver');
    second.unmount();
  });
});

describe('the avatar on Claude Desktop’s icon', () => {
  it('goes off and on again for every account', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    renderWithProviders(<AppearanceSettings />, { connection });
    const toggle = await screen.findByRole('switch', { name: '桌面版的 Dock 圖示顯示帳號頭像' });
    expect(toggle).toBeChecked();

    await act(async () => toggle.click());
    await waitFor(async () =>
      expect((await connection.client.call('prefs.get', null)).desktopIconAvatar).toBe(false),
    );
    expect(toggle).not.toBeChecked();

    await act(async () => toggle.click());
    await waitFor(() => expect(toggle).toBeChecked());
  });

  it('speaks of the taskbar on Windows', async () => {
    pretendPlatform('windows');
    renderWithProviders(<AppearanceSettings />);
    expect(
      await screen.findByRole('switch', { name: '桌面版的工作列圖示顯示帳號頭像' }),
    ).toBeVisible();
    expect(document.body.textContent).not.toContain('Dock');
  });
});

describe('appearance choices', () => {
  it('shows a choice at once, and goes back when it is not kept', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    let refuse: (() => void) | undefined;
    connection.client.call = ((method: string, params: unknown) =>
      method === 'prefs.update'
        ? new Promise((_, reject) => {
            refuse = () => reject(new Error('refused'));
          })
        : call(method as never, params as never)) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<AppearanceSettings />, { connection });

    const dark = await screen.findByRole('radio', { name: '深色' });
    await user.click(dark);
    expect(dark).toBeChecked();

    await act(async () => refuse?.());
    await waitFor(() => expect(screen.getByRole('radio', { name: '跟隨系統' })).toBeChecked());
    expect(screen.getByRole('radio', { name: '深色' })).not.toBeChecked();
    unmount();
  });
});
