import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { FoldersPage } from './FoldersPage';

async function folderRow(name: string) {
  const target = await screen.findByRole('button', { name }, { timeout: 3000 });
  const row = target.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

/** Opens a folder's settings by clicking its row, as people do. */
async function openFolder(user: ReturnType<typeof renderWithProviders>['user'], name: string) {
  await user.click(await screen.findByRole('button', { name }, { timeout: 3000 }));
  return screen.findByRole('dialog', { name });
}

async function folderAt(connection: MockConnection, suffix: string) {
  const folders = await connection.client.call('folder.list', null);
  return folders.find((folder) => folder.path.endsWith(suffix));
}

describe('FoldersPage', () => {
  it('lets each account be switched on and off for a folder, at once', async () => {
    const { user, connection, unmount } = renderWithProviders(<FoldersPage />);
    const sheet = await openFolder(user, 'app');
    const research = within(sheet).getByRole('switch', { name: 'Research 可以存取' });
    expect(research).not.toBeChecked();

    expect(within(sheet).queryByRole('button', { name: /Research 的權限/ })).toBeNull();

    await user.click(research);
    expect(research).toBeChecked();
    await waitFor(async () => {
      expect((await folderAt(connection, '/Developer/app'))?.instances).toEqual([
        ids.work,
        ids.personal,
        ids.research,
      ]);
    });
    // An account given access may change the folder, like the others.
    expect(within(sheet).getByRole('button', { name: /Research 的權限/ })).toHaveTextContent(
      '可以修改',
    );
    expect((await folderAt(connection, '/Developer/app'))?.readOnly).toEqual([]);

    const work = within(sheet).getByRole('switch', { name: 'Work 可以存取' });
    await user.click(work);
    await waitFor(async () => {
      expect((await folderAt(connection, '/Developer/app'))?.instances).toEqual([
        ids.personal,
        ids.research,
      ]);
    });
    expect(work).not.toBeChecked();
    unmount();
  });

  it('names the accounts that only read a folder in its row, after those that change it', async () => {
    const { unmount } = renderWithProviders(<FoldersPage />);
    const app = await folderRow('app');
    expect(within(app).getByText('可以存取：Work、Personal')).toBeInTheDocument();
    expect(within(app).queryByText(/只能讀取/)).toBeNull();

    const papers = await folderRow('papers');
    expect(within(papers).getByText('可以存取：Research、Work')).toBeInTheDocument();
    expect(within(papers).getByText('Work 只能讀取')).toBeVisible();
    // Only real problems come first; a folder some accounts only read is sorted by path.
    const rows = within(screen.getByRole('list', { name: '共用資料夾' })).getAllByRole('listitem');
    expect(rows.indexOf(papers)).toBe(rows.length - 1);
    unmount();
  });

  it('says a folder can be used again only when a recheck fixed it', async () => {
    const { user, unmount } = renderWithProviders(<FoldersPage />);
    const app = await folderRow('app');
    await user.click(within(app).getByRole('button', { name: '「app」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '重新檢查' }));
    const blocked = await folderRow('screenshots');
    await user.click(within(blocked).getByRole('button', { name: '重新檢查' }));
    expect(await screen.findByText('「screenshots」可以使用了。')).toBeInTheDocument();
    // Both checks took as long; the folder that was fine all along got no notice.
    expect(screen.queryByText('「app」可以使用了。')).not.toBeInTheDocument();
    unmount();
  });

  it('shows a folder macOS refuses for a while calmly, with what can cause it', async () => {
    const { unmount } = renderWithProviders(<FoldersPage />);
    const row = await folderRow('screenshots');
    expect(within(row).getByText('暫時無法存取')).toBeInTheDocument();
    expect(within(row).getByText(/起暫時無法存取$/)).toBeInTheDocument();
    expect(within(row).getByText(/隱私權與安全性/)).toBeInTheDocument();
    expect(within(row).getByRole('button', { name: '打開系統設定' })).toBeInTheDocument();
    unmount();
  });

  it('clears an unreachable folder by itself once it opens again', async () => {
    const { connection, unmount } = renderWithProviders(<FoldersPage />);
    const row = await folderRow('app');
    expect(within(row).queryByText('暫時無法存取')).toBeNull();

    act(() => connection.scenarios.folderRefused(true));
    const refused = await folderRow('screenshots');
    expect(await within(refused).findByText('暫時無法存取')).toBeInTheDocument();

    act(() => connection.scenarios.folderRefused(false));
    await waitFor(() => expect(within(refused).queryByText('暫時無法存取')).toBeNull());
    expect(within(refused).queryByText(/起暫時無法存取$/)).toBeNull();
    unmount();
  });

  it('lets one account only read a folder, at once', async () => {
    const { user, connection, unmount } = renderWithProviders(<FoldersPage />);
    const call = vi.spyOn(connection.client, 'call');
    const sheet = await openFolder(user, 'app');
    const work = within(sheet).getByRole('button', { name: /Work 的權限/ });
    expect(work).toHaveTextContent('可以修改');

    await user.click(work);
    await user.click(await screen.findByRole('option', { name: '只能讀取' }));
    expect(work).toHaveTextContent('只能讀取');
    const folder = await folderAt(connection, '/Developer/app');
    expect(call).toHaveBeenCalledWith('folder.setReadOnly', {
      id: folder?.id,
      instance: ids.work,
      readOnly: true,
    });
    await waitFor(async () => {
      expect((await folderAt(connection, '/Developer/app'))?.readOnly).toEqual([ids.work]);
    });
    expect(within(sheet).getByRole('button', { name: /Personal 的權限/ })).toHaveTextContent(
      '可以修改',
    );
    await user.click(within(sheet).getByRole('button', { name: '完成' }));
    expect(await within(await folderRow('app')).findByText('Work 只能讀取')).toBeVisible();
    unmount();
  });

  it('warns about edits at the same time only while two or more accounts can change a folder', async () => {
    const { user, unmount } = renderWithProviders(<FoldersPage />);
    const hint = /多個帳號可以同時修改這個資料夾/;
    const papers = await openFolder(user, 'papers');
    expect(within(papers).queryByText(hint)).toBeNull();

    await user.click(within(papers).getByRole('button', { name: /Work 的權限/ }));
    await user.click(await screen.findByRole('option', { name: '可以修改' }));
    expect(within(papers).getByText(hint)).toHaveTextContent(
      '後存的會蓋過先存的；建議各自在不同的 git 分支或 worktree 上工作。',
    );

    await user.click(within(papers).getByRole('switch', { name: 'Research 可以存取' }));
    await waitFor(() => expect(within(papers).queryByText(hint)).toBeNull());
    unmount();
  });

  it('stops sharing from a folder’s settings after asking', async () => {
    const { user, connection, unmount } = renderWithProviders(<FoldersPage />);
    const sheet = await openFolder(user, 'app');
    await user.click(within(sheet).getByRole('button', { name: '停止共用…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '停止共用「app」？' });
    expect(dialog).toHaveTextContent('Work、Personal 將無法再存取這個資料夾');
    expect(screen.queryByRole('dialog', { name: 'app' })).not.toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '停止共用' }));
    await waitFor(async () => {
      expect(await folderAt(connection, '/Developer/app')).toBeUndefined();
    });
    unmount();
  });
});
