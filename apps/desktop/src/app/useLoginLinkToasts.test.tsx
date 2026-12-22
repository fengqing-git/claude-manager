import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import { queryKeys } from '@/ipc/queryKeys';
import type { DaemonEvent, LoginOutcome, LoginRequest } from '@/ipc/types';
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

/** The window, with what the daemon tells of a sign-in played to it by hand. */
async function renderPlayed(options: RenderOptions = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = connection.client.subscribe.bind(connection.client);
  vi.spyOn(connection.client, 'subscribe').mockImplementation((listener) => {
    listeners.add(listener);
    return subscribe(listener);
  });
  const call = vi.spyOn(connection.client, 'call');
  const external = vi.spyOn(connection.host, 'openExternal');
  const copy = vi.spyOn(connection.host, 'copyText');
  const view = await renderListener({ ...options, connection });
  const play = (event: DaemonEvent) =>
    act(async () => {
      for (const listener of listeners) listener(event);
    });
  return {
    ...view,
    tell: (request: LoginRequest) => play({ event: 'login.requested', data: request }),
    finish: (outcome: LoginOutcome) =>
      play({
        event: 'login.finished',
        data: { requestId: HELD.requestId, instance: HELD.instance, outcome },
      }),
    opened: () => call.mock.calls.filter(([method]) => method === 'browser.open'),
    /** Nothing ever leaves the account's Linux. */
    expectNothingLeft: () => {
      expect(external).not.toHaveBeenCalled();
      expect(copy).not.toHaveBeenCalled();
    },
  };
}

const READY: LoginRequest = {
  requestId: 'held-request',
  instance: ids.work,
  url: 'https://claude.ai/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback&state=private-test',
  createdAt: '2026-12-03T10:00:00Z',
};
/** The same while Work's Linux has no Chrome. */
const HELD: LoginRequest = { ...READY, browser: { kind: 'preparing' } };
const NOT_INSTALLED: LoginRequest = {
  ...HELD,
  browser: {
    kind: 'failed',
    error: apiError('desktop_install_failed', 'exit status 100', {
      account: 'claude1',
      app: 'chrome',
      reason: 'download',
    }),
  },
};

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

  it('says where the code goes when the page shows one, and offers the page nowhere else', async () => {
    pretendPlatform('windows');
    const { connection, user, unmount } = await renderListener();
    const call = vi.spyOn(connection.client, 'call');
    const external = vi.spyOn(connection.host, 'openExternal');
    try {
      connection.scenarios.signInLink(1);
      const toast = await findToast('請在 Work 的 Chrome 登入');
      expect(toast.getByText(/把頁面顯示的驗證碼貼回原本那個 Claude 對話的終端機/)).toBeVisible();
      expect(toast.queryByText(/瀏覽器/)).toBeNull();
      expect(toast.queryByRole('button', { name: /拷貝/ })).toBeNull();
      await user.click(toast.getByRole('button', { name: '在 Chrome 重新開啟' }));
      expect(call).toHaveBeenCalledWith('browser.open', {
        instance: ids.work,
        url: expect.stringMatching(/^https:\/\/claude\.ai\/oauth\/authorize\?/),
      });
      expect(external).not.toHaveBeenCalled();
    } finally {
      unmount();
    }
  });

  it('says that the page waits for Chrome, then where to sign in once it is there', async () => {
    const { tell, finish, opened, expectNothingLeft, unmount } = await renderPlayed();
    try {
      await tell(HELD);
      const waiting = await findToast('正在準備 Work 的 Chrome…');
      expect(
        waiting.getByText('第一次使用要先下載，可能要幾分鐘。好了會自動開啟登入頁。'),
      ).toBeVisible();
      expect(waiting.queryByText(/瀏覽器/)).toBeNull();
      expect(waiting.queryByRole('button', { name: /拷貝|開啟/ })).toBeNull();

      await tell(READY);
      const toast = await findToast('請在 Work 的 Chrome 登入');
      expect(toast.getByRole('button', { name: '在 Chrome 重新開啟' })).toBeVisible();
      await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
      // Its page is in Chrome by now: the word of it stays, and nothing went wrong.
      await finish('dismissed');
      expect(screen.queryByText('Work 的登入頁沒有開啟')).toBeNull();
      expect(toastQueue.visibleToasts).toHaveLength(1);
      expect(opened()).toHaveLength(0);
      expectNothingLeft();
    } finally {
      unmount();
    }
  });

  it('says why Chrome is not there, and tries again', async () => {
    const { tell, opened, expectNothingLeft, user, unmount } = await renderPlayed();
    try {
      await tell(HELD);
      await tell(NOT_INSTALLED);
      const toast = await findToast('Work 的登入頁還打不開');
      // Chrome, not Claude Desktop, which the same error is about elsewhere.
      expect(
        toast.getByText(/^無法在沙箱裡安裝 Chrome。請確認帳號的代理伺服器可以連線/),
      ).toBeVisible();
      await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
      await user.click(toast.getByRole('button', { name: '再試一次' }));
      expect(opened()).toEqual([['browser.open', { instance: ids.work, url: HELD.url }]]);
      await tell(HELD);
      await findToast('正在準備 Work 的 Chrome…');
      expectNothingLeft();
    } finally {
      unmount();
    }
  });

  it.each([
    ['is still being installed', HELD],
    ['could not be installed', NOT_INSTALLED],
  ])('tells to sign in again when the sign-in ends while Chrome %s', async (_when, request) => {
    const { tell, finish, opened, unmount } = await renderPlayed();
    try {
      await tell(request);
      await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
      await finish('expired');
      const toast = await findToast('Work 的登入頁沒有開啟');
      expect(toast.getByText(/請在 Claude Code 再輸入一次 \/login。$/)).toBeVisible();
      await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
      expect(opened()).toHaveLength(0);
    } finally {
      unmount();
    }
  });

  it('says nothing more of one that was put away, or asked for anew', async () => {
    const { tell, finish, unmount } = await renderPlayed();
    try {
      await tell(HELD);
      await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
      await finish('dismissed');
      await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(0));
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
