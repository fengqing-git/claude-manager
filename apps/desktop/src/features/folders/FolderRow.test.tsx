import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import type { FolderView } from '@/ipc/types';
import { pretendPlatform, sampleSnapshot } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ListGroup } from '@/ui/List';
import { FolderRow } from './FolderRow';

const REFUSED = {
  cause: 'refused',
  osError: { code: 'EPERM', message: 'Operation not permitted (os error 1)' },
} as const;

function renderFolder(changes: Partial<FolderView>) {
  const snapshot = sampleSnapshot();
  const [first] = snapshot.folders;
  if (!first) throw new Error('no sample folder');
  const folder: FolderView = { ...first, ...changes };
  const connection = createMockConnection({ live: false, latency: 0 });
  const reveal = vi.spyOn(connection.host, 'revealInFinder');
  const openSettings = vi.spyOn(connection.host, 'openSystemSettings');
  const view = renderWithProviders(
    <ListGroup>
      <FolderRow
        folder={folder}
        accounts={snapshot.instances}
        onOpen={() => {}}
        onStopSharing={() => {}}
      />
    </ListGroup>,
    { connection },
  );
  return { ...view, folder, reveal, openSettings };
}

async function folderRow(name: string) {
  const row = (await screen.findByRole('button', { name })).closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

/** The notice under the row that explains the problem and offers the fix. */
function problemArea(title: string | RegExp) {
  const area = screen.getByText(title).parentElement;
  if (!area) throw new Error('no problem area');
  return area;
}

describe('FolderRow', () => {
  it('walks through folder permissions in File Explorer on Windows', async () => {
    pretendPlatform('windows');
    const { user, folder, reveal, unmount } = renderFolder({
      state: 'inaccessible',
      issue: { cause: 'noPermission' },
    });
    const row = await folderRow('app');

    expect(within(row).getByText('無法存取')).toBeVisible();
    const problem = problemArea('Windows 不讓 Claude Manager 開啟這個資料夾');
    expect(problem).toHaveTextContent('在檔案總管對「app」按右鍵 ›「內容」›「安全性」');
    expect(problem).toHaveTextContent('讓你的使用者帳戶可以讀取和寫入');

    await user.click(within(problem).getByRole('button', { name: '在檔案總管中顯示' }));
    expect(reveal).toHaveBeenCalledWith(folder.path);

    expect(screen.queryByRole('button', { name: '打開系統設定' })).toBeNull();
    expect(within(row).queryByText('被 macOS 擋下')).toBeNull();
    expect(row.textContent).not.toContain('macOS');
    expect(row.textContent).not.toContain('隱私權與安全性');
    unmount();
  });

  it('says macOS refused the background service, and why that can be', async () => {
    pretendPlatform('mac');
    const { user, openSettings, unmount } = renderFolder({
      state: 'inaccessible',
      issue: REFUSED,
    });
    const row = await folderRow('app');

    expect(within(row).getByText('被 macOS 擋下')).toBeVisible();
    const problem = problemArea('macOS 拒絕了 Claude Manager 的背景服務');
    expect(problem).toHaveTextContent(
      '「隱私權與安全性」›「檔案與資料夾」的設定、資安軟體，或一時的拒絕',
    );

    await user.click(within(problem).getByRole('button', { name: '打開系統設定' }));
    expect(openSettings).toHaveBeenCalledWith('filesAndFolders');
    expect(within(problem).getByRole('button', { name: '重新檢查' })).toBeVisible();

    await user.click(within(problem).getByRole('button', { name: '詳細資訊' }));
    expect(problem).toHaveTextContent('EPERM');
    expect(problem).toHaveTextContent('Operation not permitted');
    expect(row.textContent).not.toContain('檔案總管');
    unmount();
  });

  it('sends people to Finder, not the privacy settings, for the folder’s own permissions', async () => {
    pretendPlatform('mac');
    const { user, folder, reveal, unmount } = renderFolder({
      state: 'inaccessible',
      issue: { cause: 'noPermission', osError: { code: 'EACCES', message: 'Permission denied' } },
    });
    const row = await folderRow('app');

    expect(within(row).getByText('沒有權限')).toBeVisible();
    const problem = problemArea('你的使用者帳戶沒有這個資料夾的權限');
    expect(problem).toHaveTextContent('「取得資訊」，在「共享與權限」給自己「讀取和寫入」');

    await user.click(within(problem).getByRole('button', { name: '在 Finder 中顯示' }));
    expect(reveal).toHaveBeenCalledWith(folder.path);
    expect(screen.queryByRole('button', { name: '打開系統設定' })).toBeNull();
    expect(row.textContent).not.toContain('隱私權與安全性');
    unmount();
  });

  it('shows a folder the daemon keeps finding refused as unreachable since then, calmly', async () => {
    pretendPlatform('mac');
    const since = new Date();
    since.setHours(9, 5, 0, 0);
    const { unmount } = renderFolder({
      state: 'inaccessible',
      issue: { ...REFUSED, unreachableSince: since.toISOString() },
    });
    const row = await folderRow('app');

    expect(within(row).getByText('暫時無法存取')).toBeVisible();
    expect(within(row).queryByText('被 macOS 擋下')).toBeNull();
    const problem = problemArea(/起暫時無法存取$/);
    expect(problem).toHaveTextContent(/9:05/);
    expect(problem).toHaveTextContent('macOS 拒絕了 Claude Manager 的背景服務');
    expect(problem).toHaveTextContent('恢復後，帳號會自動重新取得這個資料夾');
    expect(within(problem).getByRole('button', { name: '重新檢查' })).toBeVisible();
    expect(within(problem).getByRole('button', { name: '打開系統設定' })).toBeVisible();
    expect(row.querySelector('[data-tone="warn"]')).not.toBeNull();
    unmount();
  });

  it('names the disk that is not connected', async () => {
    pretendPlatform('mac');
    const { unmount } = renderFolder({
      path: '/Volumes/Backup/app',
      state: 'missing',
      issue: { cause: 'diskMissing' },
    });
    const row = await folderRow('app');

    expect(within(row).getByText('磁碟未連接')).toBeVisible();
    const problem = problemArea('「Backup」磁碟沒有連接');
    expect(problem).toHaveTextContent('接上後，帳號會自動重新取得這個資料夾。');
    expect(within(problem).getByRole('button', { name: '停止共用…' })).toBeVisible();
    unmount();
  });

  it('does not blame the privacy settings when the cause is unknown', async () => {
    pretendPlatform('mac');
    const { unmount } = renderFolder({
      state: 'inaccessible',
      issue: { osError: { code: 'EIO', message: 'Input/output error (os error 5)' } },
    });
    const row = await folderRow('app');

    expect(within(row).getByText('無法開啟')).toBeVisible();
    expect(problemArea('Claude Manager 無法開啟這個資料夾')).toHaveTextContent('磁碟可能沒有回應');
    expect(row.textContent).not.toContain('隱私權與安全性');
    expect(screen.queryByRole('button', { name: '打開系統設定' })).toBeNull();
    unmount();
  });
});
