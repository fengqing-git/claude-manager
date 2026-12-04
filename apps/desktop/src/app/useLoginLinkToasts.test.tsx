import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { queryKeys } from '@/ipc/queryKeys';
import type { DaemonEvent, LoginRequest } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { type RenderOptions, renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useLoginLinkToasts } from './useLoginLinkToasts';

function Listener() {
  useLoginLinkToasts();
  return null;
}

async function renderListener(options: RenderOptions = {}) {
  const connection = options.connection ?? createMockConnection({ live: false, latency: 0 });
  const view = renderWithProviders(<Listener />, { path: '/accounts', ...options, connection });
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  return view;
}

async function findToast(title: string) {
  const region = await screen.findByRole('region', { name: /通知|Notifications/ });
  const toast = (await within(region).findByText(title)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('Missing sign-in toast');
  return within(toast);
}

afterEach(() => {
  toastQueue.clear();
  vi.restoreAllMocks();
});

describe('account browser sign-in requests', () => {
  it('leaves an engine’s sign-in to its own panel', async () => {
    const { connection, unmount } = await renderListener();
    try {
      connection.scenarios.engines(2, 'desktopOnly');
      await connection.client.call('engine.authorize', {
        instance: ids.personal,
        engine: 'desktop',
      });
      await waitFor(async () =>
        expect(
          (await connection.client.call('browser.status', { instance: ids.personal })).state,
        ).toBe('running'),
      );
      expect(toastQueue.visibleToasts).toHaveLength(0);
    } finally {
      unmount();
    }
  });

  it('explains the native block and explicitly retries the same account’s URL', async () => {
    pretendPlatform('windows');
    const { connection, user, unmount } = await renderListener();
    const call = vi.spyOn(connection.client, 'call');
    const external = vi.spyOn(connection.host, 'openExternal');
    const copy = vi.spyOn(connection.host, 'copyText');
    try {
      connection.scenarios.signInLink(1);
      const toast = await findToast('Work 的登入瀏覽器尚無法開啟');
      expect(toast.getByText(/部分瀏覽器檔案遺失/)).toBeVisible();
      expect(toast.getByText(/把頁面顯示的驗證碼貼回原本那個 Claude 對話的終端機/)).toBeVisible();
      await user.click(toast.getByRole('button', { name: '重試開啟瀏覽器' }));
      await waitFor(() =>
        expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toHaveLength(2),
      );
      const requests = call.mock.calls.filter(([method]) => method === 'browser.open');
      expect(requests[0]?.[1]).toMatchObject({
        instance: ids.work,
        url: expect.stringMatching(/^https:\/\/claude\.ai\/oauth\/authorize\?/),
      });
      expect(requests[1]?.[1]).toEqual(requests[0]?.[1]);
      expect(external).not.toHaveBeenCalled();
      expect(copy).not.toHaveBeenCalled();
      expect(call.mock.calls.some(([method]) => method === 'instance.start')).toBe(false);
    } finally {
      unmount();
    }
  });

  it('uses browser status events and English while the daemon alone opens the request', async () => {
    const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
    const call = vi.spyOn(connection.client, 'call');
    const { unmount, queryClient } = await renderListener({ connection, language: 'en' });
    try {
      connection.scenarios.signInLink(1);
      const toast = await findToast('Sign in using Work’s browser');
      expect(
        toast.getByText(
          'After signing in, paste the code shown on the page into the terminal of the original Claude conversation.',
        ),
      ).toBeVisible();
      await waitFor(() =>
        expect(queryClient.getQueryData(queryKeys.browser(ids.work))).toMatchObject({
          state: 'running',
        }),
      );
      await waitFor(() => expect(queryClient.getQueryData(queryKeys.logins)).toEqual([]));
      expect(toast.queryByRole('button', { name: 'Retry opening browser' })).toBeNull();
      expect(toast.getByText(/paste the code shown on the page/)).toBeVisible();
      expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toHaveLength(1);
    } finally {
      unmount();
    }
  });

  it('tells to sign in in the account’s Chrome with the team browser, with nothing to paste', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0, guestBrowser: true });
    const call = vi.spyOn(connection.client, 'call');
    const external = vi.spyOn(connection.host, 'openExternal');
    const { user, unmount, queryClient } = await renderListener({ connection });
    try {
      connection.scenarios.signInLink(1);
      const toast = await findToast('請在 Work 的 Chrome 登入');
      expect(toast.getByText('登入完成後，原本的 Claude Code 會自己接著進行。')).toBeVisible();
      expect(toast.queryByText(/驗證碼/)).toBeNull();
      // Handed to Chrome, the request is over; the word of it stays.
      await waitFor(() => expect(queryClient.getQueryData(queryKeys.logins)).toEqual([]));
      await user.click(toast.getByRole('button', { name: '在 Chrome 重新開啟' }));
      await waitFor(() =>
        expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toHaveLength(2),
      );
      expect(external).not.toHaveBeenCalled();
    } finally {
      unmount();
    }
  });

  it('words a request still waiting anew when the team browser turns on', async () => {
    const { connection, unmount } = await renderListener();
    try {
      connection.scenarios.signInLink(1);
      const blocked = 'Work 的登入瀏覽器尚無法開啟';
      await findToast(blocked);
      connection.scenarios.guestBrowser(true);
      // Chrome in Linux takes the page; this link shows a code, which still works anywhere.
      const toast = await findToast('請在 Work 的 Chrome 登入');
      expect(toast.getByRole('button', { name: '拷貝登入連結' })).toBeVisible();
      await waitFor(() => expect(screen.queryByText(blocked)).toBeNull());
    } finally {
      unmount();
    }
  });

  it('shows pending snapshot requests without opening them a second time', async () => {
    pretendPlatform('windows');
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    connection.scenarios.signInLink(1);
    const { unmount } = await renderListener({ connection });
    try {
      await findToast('Work 的登入瀏覽器尚無法開啟');
      expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toHaveLength(1);
    } finally {
      unmount();
    }
  });

  it('does not retry a request whose account is not in the snapshot', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const subscribe = connection.client.subscribe.bind(connection.client);
    let receive: ((event: DaemonEvent) => void) | undefined;
    vi.spyOn(connection.client, 'subscribe').mockImplementation((listener) => {
      receive = listener;
      return subscribe(listener);
    });
    const { unmount } = await renderListener({ connection });
    try {
      const request: LoginRequest = {
        requestId: 'unknown-request',
        instance: 'unknown-account',
        url: 'https://claude.ai/oauth/authorize?state=private-test',
        createdAt: new Date().toISOString(),
      };
      receive?.({ event: 'login.requested', data: request });
      const toast = await findToast('請在帳號瀏覽器登入');
      expect(toast.queryByRole('button', { name: '重試開啟瀏覽器' })).toBeNull();
    } finally {
      unmount();
    }
  });
});
