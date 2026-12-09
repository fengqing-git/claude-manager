import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { DaemonEvent } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useNoticeToasts } from './useNoticeToasts';

function Listener() {
  useNoticeToasts();
  return null;
}

async function renderListener(connection = createMockConnection({ live: false, latency: 0 })) {
  const view = renderWithProviders(<Listener />, { connection, path: '/accounts' });
  await waitFor(() => expect(view.queryClient.getQueryData(queryKeys.instances)).toBeDefined());
  return view;
}

async function findToast(title: string) {
  const toasts = await screen.findByRole('region', { name: /通知|Notifications/ });
  const toast = (await within(toasts).findByText(title)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('no toast');
  return within(toast);
}

/** Lets a test send an event to the app as if the background service had sent it. */
function eventFeed(connection: MockConnection) {
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = connection.client.subscribe;
  connection.client.subscribe = (listener) => {
    listeners.add(listener);
    const stop = subscribe(listener);
    return () => {
      listeners.delete(listener);
      stop();
    };
  };
  return (event: DaemonEvent) => {
    for (const listener of listeners) listener(event);
  };
}

afterEach(() => toastQueue.clear());

describe('an account stopped because nobody is signed in', () => {
  it('says it stopped and why, with nothing to press', async () => {
    const { connection, unmount } = await renderListener();
    connection.scenarios.endAccess(1, 'auth_required');
    const toast = await findToast('Work 已停止');
    expect(toast.getByText('請先登入')).toBeInTheDocument();
    expect(toast.queryByRole('button', { name: /升級|續費/ })).toBeNull();
    unmount();
  });
});

describe('a copy of a company seat found out while it runs', () => {
  it('says it stopped, why, and to ask the company, with nothing to press', async () => {
    const { connection, unmount } = await renderListener();
    act(() => connection.scenarios.copyBlocked(1, true));
    const toast = await findToast('Work 已停止');
    expect(
      toast.getByText(
        '這個帳號登入的是公司管理的 Claude 帳號。公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。',
      ),
    ).toBeInTheDocument();
    // Only the toast's own dismiss: there is no fix to offer.
    expect(toast.getAllByRole('button').map((button) => button.getAttribute('aria-label'))).toEqual(
      ['關閉'],
    );
    unmount();
  });
});

describe('an account left idle', () => {
  it('says it stopped and after how long', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    act(() =>
      send({
        event: 'notice',
        data: { code: 'idle_stopped', instance: ids.work, params: { minutes: '45' } },
      }),
    );
    await findToast('Work 閒置 45 分鐘，已自動停止');
    unmount();
  });

  it.each([
    [
      'browser_memory_warning',
      'Work 的瀏覽器正在使用大量記憶體',
      '如果繼續增加，Claude Manager 會停止最耗記憶體的網頁，必要時關閉瀏覽器。',
    ],
    [
      'browser_memory_page_stopped',
      '已停止 Work 瀏覽器中的一個網頁',
      '這個網頁使用了過多記憶體，重新載入即可繼續。',
    ],
    [
      'browser_memory_closed',
      '已關閉 Work 的瀏覽器',
      '瀏覽器使用了過多記憶體，為了保護電腦已將它關閉。資料都已保留，可以再次開啟。',
    ],
  ] as const)('explains the browser memory notice %s', async (code, title, description) => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    act(() => send({ event: 'notice', data: { code, instance: ids.work } }));
    const toast = await findToast(title);
    expect(toast.getByText(description)).toBeInTheDocument();
    unmount();
  });

  it('ignores a notice about an account it doesn’t know', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    act(() =>
      send({
        event: 'notice',
        data: { code: 'idle_stopped', instance: 'missing', params: { minutes: '45' } },
      }),
    );
    expect(screen.queryByText(/閒置/)).toBeNull();
    unmount();
  });
});

describe('a goal’s lead with no other lead card to take over', () => {
  it('says how much its lead used and what would help', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const send = eventFeed(connection);
    const { unmount } = await renderListener(connection);
    const params = { goal: 'o1', title: '登入頁', name: 'Work', window: 'weekly', percent: '91' };
    act(() =>
      send({
        event: 'notice',
        data: { code: 'crew_lead_nearly_full', instance: ids.work, params },
      }),
    );
    const toast = await findToast('「登入頁」的駕駛員額度快用完了');
    expect(
      toast.getByText(
        'Work 的每週額度已用 91%，又沒有其他駕駛員卡能接手，可以加一張或空出一張駕駛員卡',
      ),
    ).toBeInTheDocument();
    unmount();
  });
});
