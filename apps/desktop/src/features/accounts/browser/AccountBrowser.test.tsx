import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { BrowserStatus } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { OverviewPage } from '../OverviewPage';
import { AccountBrowserNotice } from './AccountBrowserStatus';

function stopped(error: BrowserStatus['error']): BrowserStatus {
  return {
    instance: ids.research,
    state: 'stopped',
    unavailable: null,
    error,
    fingerprintVersion: 2,
  };
}

describe('account browser controls', () => {
  it('opens and closes the selected account browser without starting Linux', async () => {
    const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
    const call = vi.spyOn(connection.client, 'call');
    const { user, queryClient, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      await user.click(await screen.findByRole('button', { name: '開啟 Research 的瀏覽器' }));
      await waitFor(() =>
        expect(queryClient.getQueryData(queryKeys.browser(ids.research))).toMatchObject({
          state: 'running',
        }),
      );
      expect(call).toHaveBeenCalledWith('browser.open', { instance: ids.research });
      expect(call.mock.calls.some(([method]) => method === 'instance.start')).toBe(false);
      const row = screen.getByRole('button', { name: '開啟 Research 的瀏覽器' }).closest('li');
      if (!row) throw new Error('Missing account row');
      expect(within(row).getByText('瀏覽器已開啟')).toBeVisible();
      await user.click(within(row).getByRole('button', { name: /Research.*動作|Research.*選單/ }));
      await user.click(await screen.findByRole('menuitem', { name: '關閉瀏覽器' }));
      await waitFor(() =>
        expect(queryClient.getQueryData(queryKeys.browser(ids.research))).toMatchObject({
          state: 'stopped',
        }),
      );
      expect(call).toHaveBeenCalledWith('browser.close', { instance: ids.research });
    } finally {
      unmount();
    }
  });

  it('explains the native gate and never falls back to an external browser or clipboard', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    const external = vi.spyOn(connection.host, 'openExternal');
    const copy = vi.spyOn(connection.host, 'copyText');
    const { user, unmount } = renderWithProviders(<OverviewPage />, { connection });
    try {
      await user.click(await screen.findByRole('button', { name: '開啟 Research 的瀏覽器' }));
      const row = screen.getByRole('button', { name: '開啟 Research 的瀏覽器' }).closest('li');
      if (!row) throw new Error('Missing account row');
      expect(
        await within(row).findByText(
          '部分瀏覽器檔案遺失。如果是被防毒軟體隔離，請將檔案還原；否則請重新安裝 Claude Manager。',
        ),
      ).toBeVisible();
      expect(within(row).getByText('瀏覽器尚無法開啟')).toBeVisible();
      expect(external).not.toHaveBeenCalled();
      expect(copy).not.toHaveBeenCalled();
    } finally {
      unmount();
    }
  });

  it('explains a browser that was closed for using too much memory', async () => {
    const memory = stopped({
      code: 'cancelled',
      message: 'the browser used too much memory',
      params: { reason: 'browser_memory_limit' },
    });
    const { unmount } = renderWithProviders(<AccountBrowserNotice status={memory} />);
    expect(
      await screen.findByText(
        '此帳號的瀏覽器使用了過多記憶體，為了保護電腦已將它關閉。資料都已保留，可以再次開啟。',
      ),
    ).toBeVisible();
    unmount();
  });

  it('tells the person to reinstall when the browser files fail verification', async () => {
    const invalid: BrowserStatus = {
      ...stopped(null),
      state: 'blocked',
      unavailable: 'coreInvalid',
    };
    const { unmount } = renderWithProviders(<AccountBrowserNotice status={invalid} />);
    expect(
      await screen.findByText('瀏覽器檔案不完整或已被更動，請重新安裝 Claude Manager。'),
    ).toBeVisible();
    unmount();
  });

  it('says nothing about a browser that was simply closed', async () => {
    const { unmount } = renderWithProviders(
      <>
        <p>rendered</p>
        <AccountBrowserNotice status={stopped(null)} />
      </>,
    );
    await screen.findByText('rendered');
    expect(screen.queryByText(/記憶體/)).toBeNull();
    expect(screen.queryByRole('status')).toBeNull();
    unmount();
  });
});
