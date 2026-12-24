import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { useNoticeToasts } from '@/app/useNoticeToasts';
import { createMockConnection } from '@/ipc/mock';
import { daemonFeed } from '@/test/daemonFeed';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { GuardList } from './GuardList';

function GuardWithToasts() {
  useNoticeToasts();
  return <GuardList />;
}

afterEach(() => toastQueue.clear());

describe('the git guard', () => {
  it('lists what it took out and puts it back on request', async () => {
    const { user, connection, unmount } = renderWithProviders(<GuardList />);
    const heading = await screen.findByRole('heading', { name: 'Git 防護' });
    const section = heading.closest('section');
    if (!section) throw new Error('no section');
    expect(within(section).getByText('已拿掉「app」裡會執行程式的 git 設定')).toBeInTheDocument();
    expect(within(section).getByText(/claude1 加入了 core\.fsmonitor/)).toBeInTheDocument();
    expect(within(section).getByText(/~\/Developer\/app/)).toBeInTheDocument();
    expect(within(section).getByText('已放回')).toBeInTheDocument();

    await user.click(within(section).getByRole('button', { name: '放回' }));
    await waitFor(async () => {
      const items = await connection.client.call('guard.list', null);
      expect(items.find((item) => item.id === '3')?.state).toBe('restored');
    });
    expect(within(section).queryByRole('button', { name: '放回' })).not.toBeInTheDocument();
    unmount();
  });

  it('says calmly what it caught, with a way to put it back', async () => {
    const { user, connection, unmount } = renderWithProviders(<GuardWithToasts />);
    await screen.findByRole('heading', { name: 'Git 防護' });
    connection.scenarios.guardHook();
    const toasts = await screen.findByRole('region', { name: '通知' });
    expect(await within(toasts).findByText('已移走「app」的 git hook')).toBeInTheDocument();
    expect(
      within(toasts).getByText(/claude2 在沙箱裡加入了 pre-push。Mac 上沒有執行任何程式/),
    ).toBeInTheDocument();
    await user.click(within(toasts).getByRole('button', { name: '放回' }));
    await waitFor(async () => {
      const items = await connection.client.call('guard.list', null);
      expect(items[0]?.state).toBe('restored');
    });
    unmount();
  });
});

describe('a risky change the git guard couldn’t undo', () => {
  const TODO = '檢查「~/Developer/app/.git/config」之前，請不要在這個儲存庫執行 git。';

  async function notUndone(why: Record<string, string>) {
    const connection = createMockConnection({ live: false, latency: 0 });
    const feed = daemonFeed(connection);
    const { unmount } = renderWithProviders(<GuardWithToasts />, { connection });
    await act(() => feed.ready);
    const repo = '/Users/me/Developer/app';
    const params = { folder: repo, repo, path: `${repo}/.git/config`, account: 'claude2', ...why };
    feed.send({ event: 'notice', data: { code: 'git_guard_failed', instance: null, params } });
    const toasts = await screen.findByRole('region', { name: '通知' });
    await within(toasts).findByText('無法撤銷「app」裡的一項危險變更');
    return { toasts, unmount };
  }

  it('says what to do, then why in the background service’s own words', async () => {
    const { toasts, unmount } = await notUndone({ detail: 'Permission denied (os error 13)' });
    expect(
      within(toasts).getByText(`${TODO}詳細資訊：Permission denied (os error 13)`),
    ).toBeInTheDocument();
    unmount();
  });

  it('says only what to do when no reason came with it', async () => {
    const { toasts, unmount } = await notUndone({});
    expect(within(toasts).getByText(TODO)).toBeInTheDocument();
    unmount();
  });
});
