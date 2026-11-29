import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { Sidebar } from '@/app/Sidebar';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { WorkspacePage } from './WorkspacePage';

vi.mock('@/features/terminal/TerminalView', () => ({ TerminalView: () => null }));

const TITLE = '這個帳號登入的是公司管理的 Claude 帳號';
const HINT = '公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。';
const BLOCKED = '公司不允許在這裡使用';

/** Research (claude4, stopped) turns out to be an old copy of a company seat. */
function blockedResearch() {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.copyBlocked(4, true);
  return connection;
}

function workspace(connection = blockedResearch(), language?: 'en') {
  return renderWithProviders(<WorkspacePage />, {
    connection,
    path: '/accounts/4',
    route: '/accounts/$slot',
    language,
  });
}

describe('a copy of a company seat the company keeps stopped here', () => {
  it('says why in its workspace, calmly, and offers no start that would fail', async () => {
    const { unmount } = workspace();
    const strip = (await screen.findByText(`${TITLE}。`)).closest('[role="status"]');
    if (!(strip instanceof HTMLElement)) throw new Error('no notice');
    expect(strip).toHaveTextContent(`${TITLE}。${HINT}`);
    expect(within(strip).queryAllByRole('button')).toHaveLength(0);

    const toolbar = screen.getByRole('toolbar', { name: '帳號動作' });
    expect(within(toolbar).getByRole('button', { name: '啟動' })).toBeDisabled();
    expect(
      screen.getByRole('heading', { level: 1, name: 'Research' }).parentElement,
    ).toHaveTextContent(`已停止${BLOCKED}`);

    // Opening a conversation would start it, so the empty area doesn't offer one.
    expect(await screen.findByText('這個帳號無法在這裡啟動，所以不能開啟對話')).toBeVisible();
    expect(screen.getByRole('heading', { name: '沒有開啟的對話' })).toBeVisible();
    expect(screen.queryByRole('button', { name: '新增 Claude 對話' })).toBeNull();
    expect(screen.queryByRole('button', { name: '選擇資料夾…' })).toBeNull();
    expect(screen.queryByText('開啟對話時會自動啟動')).toBeNull();
    unmount();
  });

  it('turns the workspace calm the moment a running copy is found out', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = renderWithProviders(<WorkspacePage />, {
      connection,
      path: '/accounts/1',
      route: '/accounts/$slot',
    });
    const toolbar = await screen.findByRole('toolbar', { name: '帳號動作' });
    expect(within(toolbar).getByRole('button', { name: '停止' })).toBeEnabled();
    act(() => connection.scenarios.copyBlocked(1, true));
    expect(await screen.findByText(`${TITLE}。`)).toBeVisible();
    await waitFor(() =>
      expect(within(toolbar).getByRole('button', { name: '啟動' })).toBeDisabled(),
    );
    unmount();
  });

  it('is refused by the background service, wherever the start comes from', async () => {
    const connection = blockedResearch();
    for (const method of ['instance.start', 'instance.restart'] as const) {
      await expect(
        connection.client.call(method, { instance: ids.research, wait: false }),
      ).rejects.toMatchObject({ apiError: { code: 'account_copy_restricted' } });
    }
    connection.dispose();
  });

  it('stays quiet for the other accounts', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = workspace(connection);
    const toolbar = await screen.findByRole('toolbar', { name: '帳號動作' });
    await waitFor(() =>
      expect(within(toolbar).getByRole('button', { name: '啟動' })).toBeEnabled(),
    );
    expect(screen.queryByText(new RegExp(TITLE))).toBeNull();
    expect(await screen.findByRole('button', { name: '新增 Claude 對話' })).toBeVisible();
    unmount();
  });

  it('reads in the interface language', async () => {
    const { unmount } = workspace(blockedResearch(), 'en');
    expect(
      await screen.findByText('This account is signed in to a company-managed Claude account.'),
    ).toBeVisible();
    expect(
      screen.getByText(
        'Your company doesn’t allow copies of these accounts to be exported, imported or used here. If you need one, ask your company.',
      ),
    ).toBeVisible();
    expect(
      await screen.findByText('This account can’t start here, so conversations can’t open'),
    ).toBeVisible();
    unmount();
  });
});

describe('the sidebar row of such a copy', () => {
  it('shows a lock where the status dot would be, and says why', async () => {
    const { unmount } = renderWithProviders(<Sidebar isHidden={false} />, {
      connection: blockedResearch(),
    });
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    // The sample Research also helps Client A, which its name says after.
    const row = await within(nav).findByRole('link', {
      name: new RegExp(`^Research，claude4，已停止，${BLOCKED}，`),
    });
    const lock = row.querySelector(`[title="${BLOCKED}"]`);
    expect(lock).not.toBeNull();
    expect(lock?.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    const work = within(nav).getByRole('link', { name: /^Work，claude1，執行中/ });
    expect(work).not.toHaveAccessibleName(new RegExp(BLOCKED));
    expect(work.querySelector(`[title="${BLOCKED}"]`)).toBeNull();
    unmount();
  });

  it('reads in the interface language', async () => {
    const { unmount } = renderWithProviders(<Sidebar isHidden={false} />, {
      connection: blockedResearch(),
      language: 'en',
    });
    expect(
      await screen.findByRole('link', {
        name: /^Research, claude4, Stopped, Not allowed here by your company, /,
      }),
    ).toBeInTheDocument();
    unmount();
  });
});
