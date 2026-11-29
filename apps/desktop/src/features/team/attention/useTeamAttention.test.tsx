import { act, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { setCardVisible, useSeenStore } from './seen';
import { useTeamAttention } from './useTeamAttention';

function Watcher() {
  useTeamAttention();
  return null;
}

beforeEach(() => {
  useSeenStore.setState({ seen: new Set(), visible: {}, isBoardOpen: false });
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
});

function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const badge = vi.spyOn(connection.host, 'setBadgeCount');
  const bounce = vi.spyOn(connection.host, 'requestAttention');
  const rendered = renderWithProviders(<Watcher />, { connection });
  const change = (id: string, state: TeamJob['state']) =>
    act(() => {
      rendered.queryClient.setQueryData<TeamJob[]>(queryKeys.teamJobs, (jobs) =>
        jobs?.map((job) => (job.id === id ? { ...job, state } : job)),
      );
    });
  return { ...rendered, badge, bounce, change };
}

describe('the attention watcher', () => {
  it('takes what had ended at start as known, and counts new endings on the Dock', async () => {
    const { badge, change, unmount } = setup();
    await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
    change('t7k2a', 'done');
    // Done straight from work is a task from before work orders handing its work in.
    expect(
      await screen.findByText('Personal 交回了「修正登入頁的表單驗證」，待驗收'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '查看' })).toBeInTheDocument();
    await waitFor(() => expect(badge).toHaveBeenLastCalledWith(1));
    unmount();
  });

  it('opens the task on the board of its team from 查看, wherever the person is', async () => {
    const { badge, change, user, router, unmount } = setup();
    await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
    change('t7k2a', 'review');
    await user.click(await screen.findByRole('button', { name: '查看' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
    expect(router.state.location.search).toMatchObject({ tab: 'board', job: 't7k2a' });
    unmount();
  });

  it('says a task handed in waits for review, and calls it accepted only after a review', async () => {
    const { badge, change, unmount } = setup();
    await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
    change('t7k2a', 'review');
    expect(
      await screen.findByText('Personal 交回了「修正登入頁的表單驗證」，待驗收'),
    ).toBeInTheDocument();
    change('t7k2a', 'done');
    const accepted = await screen.findByText('「修正登入頁的表單驗證」驗收通過');
    expect(accepted.closest('[data-tone]')).toHaveAttribute('data-tone', 'success');
    unmount();
  });

  it.each([
    ['an account', 't7k2a', 'Personal 交回了「修正登入頁的表單驗證」，待驗收'],
    ['Codex on this computer', 'ta1x7', /交回了「把 API 客戶端改成自動重試」，待驗收$/],
    ['Aider on this computer', 'tq5s1', /交回了「補測試」，待驗收$/],
  ])(
    'marks work %s hands in with the review’s clipboard, whatever way it ended',
    async (_who, id, words) => {
      for (const ending of ['review', 'done'] as const) {
        const { badge, change, unmount } = setup();
        await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
        change(id, ending);
        const title = await screen.findByText(words);
        expect(title.closest('[data-tone]')).toHaveAttribute('data-tone', 'review');
        unmount();
        for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
      }
    },
  );

  it('stays quiet for a task in sight, which counts as seen', async () => {
    const { badge, change, unmount } = setup();
    await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
    setCardVisible('t7k2a', true);
    change('t7k2a', 'done');
    await waitFor(() => expect(useSeenStore.getState().seen.has('t7k2a:done')).toBe(true));
    expect(screen.queryByText(/交回了/)).toBeNull();
    expect(badge).toHaveBeenLastCalledWith(null);
    setCardVisible('t7k2a', false);
    unmount();
  });

  it('bounces the Dock once for a failure while the app is in the background', async () => {
    const { badge, bounce, change, unmount } = setup();
    await waitFor(() => expect(badge).toHaveBeenCalledWith(null));
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    change('t7k2a', 'failed');
    await waitFor(() => expect(bounce).toHaveBeenCalledTimes(1));
    // Without a Dock icon, the shell says the same in a system notification.
    expect(bounce).toHaveBeenCalledWith({
      task: 't7k2a',
      headline: '「修正登入頁的表單驗證」失敗了',
    });
    expect(await screen.findByText('「修正登入頁的表單驗證」失敗了')).toBeVisible();
    vi.restoreAllMocks();
    unmount();
  });
});
