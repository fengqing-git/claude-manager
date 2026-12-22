import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { DiskMissingNotice } from './DiskMissingNotice';
import { answerDisks, missingFor, placesWith, T7, unplugged } from './missingDiskTestKit';

const quiet = () => createMockConnection({ live: false, latency: 0 });

afterEach(() => toastQueue.clear());

describe('an account whose disk is missing', () => {
  it('says the same in the row and under the toolbar, and nothing once it is back', async () => {
    const view = unplugged();
    const { unmount } = renderWithProviders(
      <>
        <DiskMissingNotice view={view} shape="row" />
        <DiskMissingNotice view={view} shape="strip" />
        <DiskMissingNotice
          view={{ ...view, status: { ...view.status, diskMissing: undefined } }}
          shape="strip"
        />
      </>,
    );
    const notices = await screen.findAllByRole('status');
    const said = notices.filter((notice) => notice.textContent?.includes('磁碟「T7」未連接'));
    expect(said).toHaveLength(2);
    for (const notice of said) {
      expect(notice).toHaveTextContent('接上後，帳號會自動恢復。');
      const buttons = within(notice).getAllByRole('button');
      expect(buttons.map((button) => button.textContent)).toEqual(['重新檢查', '重新指定位置…']);
    }
    unmount();
  });

  it('looks again, and says when it is still out of reach', async () => {
    const connection = quiet();
    const asked = answerDisks(connection, () => placesWith(missingFor()));
    const { user, unmount } = renderWithProviders(
      <DiskMissingNotice view={unplugged()} shape="row" />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '重新檢查' }));
    expect(await screen.findByText(`還是打不開 ${T7}`)).toBeVisible();
    expect(asked).toHaveBeenCalledWith('diskLocation.recheck', null);
    unmount();
  });

  it('finds the disk under its new name, with every account on it', async () => {
    const connection = quiet();
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue('/Volumes/T7 Shield');
    const asked = answerDisks(connection, () => placesWith(undefined, [ids.work, ids.research]));
    const { user, unmount } = renderWithProviders(
      <DiskMissingNotice view={unplugged()} shape="strip" />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '重新指定位置…' }));
    expect(await screen.findByText('已找到 2 個帳號的沙箱')).toBeVisible();
    expect(asked).toHaveBeenCalledWith('diskLocation.relocate', {
      location: 't7',
      path: '/Volumes/T7 Shield',
    });
    unmount();
  });

  it('says in place why the picked folder is not it', async () => {
    const connection = quiet();
    vi.spyOn(connection.host, 'pickFolder').mockResolvedValue('/Volumes/Backup');
    answerDisks(connection, () =>
      Promise.reject(
        new DaemonError({
          code: 'disk_location_unusable',
          message: 'not here',
          params: { reason: 'not_here', path: '/Volumes/Backup', account: 'Research' },
        }),
      ),
    );
    const { user, unmount } = renderWithProviders(
      <DiskMissingNotice view={unplugged()} shape="row" />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '重新指定位置…' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '這個資料夾裡沒有「Research」的沙箱。',
    );
    unmount();
  });

  it('sends the person to System Settings for what macOS refuses, with its own words', async () => {
    const connection = quiet();
    const open = vi.spyOn(connection.host, 'openSystemSettings').mockResolvedValue();
    const osError = { code: 'EPERM', message: 'Operation not permitted' };
    const view = unplugged({ ...missingFor('refused'), osError });
    const { user, unmount } = renderWithProviders(<DiskMissingNotice view={view} shape="row" />, {
      connection,
    });
    await user.click(await screen.findByRole('button', { name: '打開系統設定' }));
    expect(open).toHaveBeenCalledWith('filesAndFolders');
    expect(screen.queryByRole('button', { name: '重新指定位置…' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '詳細資訊' }));
    expect(screen.getByText('Operation not permitted')).toBeVisible();
    unmount();
  });

  it('leaves out what acts on this computer in the window of another one', async () => {
    const { unmount } = renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <DiskMissingNotice view={unplugged()} shape="row" />
        <DiskMissingNotice view={unplugged(missingFor('refused'))} shape="strip" />
      </LinkedWindowProvider>,
    );
    await waitFor(() =>
      expect(screen.getAllByRole('button').map((button) => button.textContent)).toEqual([
        '重新檢查',
        '重新檢查',
      ]),
    );
    unmount();
  });

  it('has no other place to point at for an account in the default place', async () => {
    const view = unplugged(missingFor('noPermission', '/Users/me/Library/Claude Manager'));
    const { unmount } = renderWithProviders(
      <DiskMissingNotice
        view={{ ...view, instance: { ...view.instance, diskLocation: undefined } }}
        shape="row"
      />,
    );
    expect(await screen.findByRole('button', { name: '重新檢查' })).toBeVisible();
    expect(screen.queryByRole('button', { name: '重新指定位置…' })).toBeNull();
    unmount();
  });
});
