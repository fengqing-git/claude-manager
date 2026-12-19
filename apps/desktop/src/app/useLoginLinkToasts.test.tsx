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

describe('sign-in requests', () => {
  it('leaves an engine’s sign-in to its own panel', async () => {
    const { connection, queryClient, unmount } = await renderListener();
    try {
      connection.scenarios.engines(2, 'desktopOnly');
      await connection.client.call('engine.authorize', {
        instance: ids.personal,
        engine: 'desktop',
      });
      await waitFor(() =>
        expect(queryClient.getQueryData<LoginRequest[]>(queryKeys.logins)).toHaveLength(1),
      );
      expect(toastQueue.visibleToasts).toHaveLength(0);
    } finally {
      unmount();
    }
  });

  it('tells to sign in in the account’s Chrome, with nothing to paste', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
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
      const requests = call.mock.calls.filter(([method]) => method === 'browser.open');
      expect(requests[1]?.[1]).toEqual(requests[0]?.[1]);
      expect(external).not.toHaveBeenCalled();
    } finally {
      unmount();
    }
  });

  it('speaks the window’s language', async () => {
    pretendPlatform('mac');
    const { connection, unmount } = await renderListener({ language: 'en' });
    try {
      connection.scenarios.signInLink(1);
      const toast = await findToast('Sign in using Work’s Chrome');
      expect(
        toast.getByText('Once you sign in, the original Claude Code carries on by itself.'),
      ).toBeVisible();
      expect(toast.getByRole('button', { name: 'Open again in Chrome' })).toBeVisible();
    } finally {
      unmount();
    }
  });

  it('offers the link to copy when the page shows a code to paste', async () => {
    pretendPlatform('windows');
    const { connection, user, unmount } = await renderListener();
    const external = vi.spyOn(connection.host, 'openExternal');
    const copy = vi.spyOn(connection.host, 'copyText');
    try {
      connection.scenarios.signInLink(1);
      const toast = await findToast('請在 Work 的 Chrome 登入');
      expect(toast.getByText(/可以用任何瀏覽器開啟這個連結/)).toBeVisible();
      await user.click(toast.getByRole('button', { name: '拷貝登入連結' }));
      expect(copy).toHaveBeenCalledWith(
        expect.stringMatching(/^https:\/\/claude\.ai\/oauth\/authorize\?/),
      );
      expect(await screen.findByText('已拷貝登入連結')).toBeVisible();
      expect(external).not.toHaveBeenCalled();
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
      await findToast('請在 Work 的 Chrome 登入');
      expect(call.mock.calls.filter(([method]) => method === 'browser.open')).toHaveLength(1);
    } finally {
      unmount();
    }
  });

  it('does not open again a request whose account is not in the snapshot', async () => {
    pretendPlatform('mac');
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
      const toast = await findToast('請在 Chrome 登入');
      expect(toast.queryByRole('button', { name: '在 Chrome 重新開啟' })).toBeNull();
    } finally {
      unmount();
    }
  });
});
