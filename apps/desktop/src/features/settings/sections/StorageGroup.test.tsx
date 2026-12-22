import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError } from '@/ipc/errors';
import type { ApiError, DiskFolderCheck, DiskLocations, DiskPlaceView } from '@/ipc/types';
import { type DiskStub, idleAccount, sampleDiskLocations, stubDisks, T7_CHECK } from '@/test/disks';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { StorageGroup } from './StorageGroup';

const GB = 1_000_000_000;
const PICKED = '/Volumes/T7';
const DEFAULT_LINE = '預設位置 · 剩 312 GB';
const T7_LINE = '/Volumes/T7/Claude Manager Linux · 剩 410 GB';

const T7: DiskPlaceView = {
  id: 't7',
  path: '/Volumes/T7/Claude Manager Linux',
  availableBytes: 410 * GB,
  accounts: [],
};

/** A folder on the Mac's own disk, with nothing to know about it. */
const INTERNAL: DiskFolderCheck = {
  path: '/Users/me/Sandboxes/Claude Manager Linux',
  availableBytes: 312 * GB,
  fileSystem: 'APFS',
  isExternal: false,
  isEncrypted: true,
};

function refusal(reason: string, params: Record<string, string> = {}): ApiError {
  return apiError('disk_location_unusable', reason, { path: PICKED, reason, ...params });
}

function onT7(place: Partial<DiskPlaceView> = {}): DiskLocations {
  return { ...sampleDiskLocations(), locations: [{ ...T7, ...place }], newAccounts: 't7' };
}

/** The group with `line` in its row; the system's picker gives `picked`. */
async function show(line: string, stub: Partial<DiskStub> = {}, picked: string | null = PICKED) {
  pretendPlatform('mac');
  const disks = stubDisks({ locations: sampleDiskLocations(), accounts: [], ...stub });
  const pick = vi.spyOn(disks.connection.host, 'pickFolder').mockResolvedValue(picked);
  const view = renderWithProviders(<StorageGroup />, { connection: disks.connection });
  const region = await screen.findByRole('region', { name: '儲存空間' });
  await waitFor(() => expect(region).toHaveTextContent(line));
  return {
    ...view,
    pick,
    region,
    group: within(region),
    changes: () => disks.paramsOf('diskLocation.setDefault'),
    change: () => view.user.click(within(region).getByRole('button', { name: '更改…' })),
  };
}

afterEach(() => {
  toastQueue.clear();
  vi.restoreAllMocks();
});

describe('where new accounts’ sandboxes go', () => {
  it('says the usual place and its free space, with nothing to change back', async () => {
    const { group, unmount } = await show(DEFAULT_LINE);
    expect(group.getByText('新帳號的沙箱位置')).toBeVisible();
    expect(group.getByRole('button', { name: '更改…' })).toHaveAccessibleDescription(
      '新帳號的沙箱位置',
    );
    expect(group.queryByRole('button', { name: '改回預設' })).toBeNull();
    unmount();
  });

  it('shows another place by its path, whole when pointed at', async () => {
    const { group, unmount } = await show(T7_LINE, { locations: onT7() });
    const path = group.getByText('/Volumes/T7/Claude Manager Linux');
    expect(path.closest('[title]')).toHaveAttribute('title', '/Volumes/T7/Claude Manager Linux');
    expect(group.getByRole('button', { name: '改回預設' })).toBeEnabled();
    unmount();
  });

  it('says that its disk is not connected in place of the free space', async () => {
    const { region, unmount } = await show('磁碟未連接', {
      locations: onT7({
        availableBytes: undefined,
        missing: { path: T7.path, cause: 'notConnected', since: '2026-12-01T10:00:00Z' },
      }),
    });
    expect(region).not.toHaveTextContent('剩');
    unmount();
  });

  it('asks before using an external disk, and changes nothing when left', async () => {
    const { user, group, change, changes, unmount } = await show(DEFAULT_LINE, {
      check: () => T7_CHECK,
    });
    await change();
    const dialog = await screen.findByRole('alertdialog', { name: '要把沙箱放在「T7」上嗎？' });
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    expect(changes()).toEqual([]);
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(changes()).toEqual([]);
    expect(group.getByText('預設位置')).toBeVisible();
    unmount();
  });

  it('uses the external disk once that is confirmed', async () => {
    const { user, region, change, changes, unmount } = await show(DEFAULT_LINE, {
      check: () => T7_CHECK,
    });
    await change();
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '使用這個位置' }));
    await waitFor(() => expect(region).toHaveTextContent(T7_LINE));
    expect(changes()).toEqual([{ to: { kind: 'folder', path: PICKED } }]);
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    unmount();
  });

  it('uses a folder on the Mac’s own disk at once', async () => {
    const { region, change, changes, unmount } = await show(
      DEFAULT_LINE,
      { check: () => INTERNAL },
      '/Users/me/Sandboxes',
    );
    await change();
    await waitFor(() => expect(region).toHaveTextContent('~/Sandboxes/Claude Manager Linux'));
    expect(changes()).toEqual([{ to: { kind: 'folder', path: '/Users/me/Sandboxes' } }]);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('goes back to a place it knows by its id', async () => {
    const { region, change, changes, unmount } = await show(DEFAULT_LINE, {
      locations: { ...sampleDiskLocations(), locations: [T7] },
      check: () => ({ ...T7_CHECK, isExternal: false, existing: 't7' }),
    });
    await change();
    await waitFor(() => expect(region).toHaveTextContent(T7_LINE));
    expect(changes()).toEqual([{ to: { kind: 'location', id: 't7' } }]);
    unmount();
  });

  it('changes nothing when no folder is picked', async () => {
    const check = vi.fn(() => T7_CHECK);
    const { pick, change, changes, unmount } = await show(DEFAULT_LINE, { check }, null);
    await change();
    expect(pick).toHaveBeenCalledOnce();
    expect(check).not.toHaveBeenCalled();
    expect(changes()).toEqual([]);
    unmount();
  });

  it('changes back to the usual place', async () => {
    const { user, group, region, changes, unmount } = await show(T7_LINE, { locations: onT7() });
    await user.click(group.getByRole('button', { name: '改回預設' }));
    await waitFor(() => expect(region).toHaveTextContent(DEFAULT_LINE));
    expect(changes()).toEqual([{ to: { kind: 'default' } }]);
    expect(group.queryByRole('button', { name: '改回預設' })).toBeNull();
    expect(group.getByRole('button', { name: '更改…' })).toHaveFocus();
    unmount();
  });
});

describe('a folder that can’t hold sandboxes', () => {
  it.each([
    [
      refusal('not_enough_space', { needed: `${40 * GB}`, available: `${12 * GB}` }),
      '空間不足：需要 40 GB，只剩 12 GB。',
    ],
    [
      refusal('file_system', { file_system: 'ExFAT' }),
      '這個磁碟是 ExFAT 格式，放不下沙箱。請選 APFS 格式的磁碟。',
    ],
    [refusal('network'), '不能放在網路位置。'],
    [refusal('cloud'), '這個資料夾會同步到雲端，放不了沙箱。'],
    [refusal('shared', { account: 'Work' }), '這個資料夾在「Work」的共用資料夾裡，沙箱看得到它。'],
  ])('says why under the row (%#)', async (refused, words) => {
    const { group, change, changes, unmount } = await show(DEFAULT_LINE, { check: () => refused });
    await change();
    expect(await group.findByText(words)).toBeVisible();
    expect(changes()).toEqual([]);
    unmount();
  });

  it('keeps the reason until another folder is accepted', async () => {
    let answer: DiskFolderCheck | ApiError = refusal('network');
    const { user, group, region, change, pick, unmount } = await show(DEFAULT_LINE, {
      check: () => answer,
    });
    await change();
    const again = await group.findByRole('button', { name: '選其他資料夾…' });

    pick.mockResolvedValueOnce(null);
    await user.click(again);
    expect(pick).toHaveBeenCalledTimes(2);
    expect(group.getByText('不能放在網路位置。')).toBeVisible();

    answer = INTERNAL;
    await user.click(again);
    await waitFor(() => expect(region).toHaveTextContent('~/Sandboxes/Claude Manager Linux'));
    await waitFor(() => expect(group.queryByText('不能放在網路位置。')).toBeNull());
    unmount();
  });

  it('goes with 改回預設', async () => {
    const { user, group, change, unmount } = await show(T7_LINE, {
      locations: onT7(),
      check: () => refusal('network'),
    });
    await change();
    await group.findByText('不能放在網路位置。');
    await user.click(group.getByRole('button', { name: '改回預設' }));
    await waitFor(() => expect(group.queryByText('不能放在網路位置。')).toBeNull());
    unmount();
  });
});

describe('the accounts there already', () => {
  const accounts = [idleAccount('work'), idleAccount('research')];

  it('are offered to move to the new place', async () => {
    const { change, unmount } = await show(DEFAULT_LINE, {
      locations: sampleDiskLocations(accounts),
      accounts,
      check: () => INTERNAL,
    });
    await change();
    const offer = await screen.findByRole('dialog', { name: '要把現有帳號也搬過去嗎？' });
    expect(within(offer).getByRole('button', { name: '搬移 2 個' })).toBeEnabled();
    unmount();
  });

  it('are offered to move back with 改回預設', async () => {
    const place = { accounts: [{ instance: ids.work, bytes: 10 * GB, neededBytes: 11 * GB }] };
    const { user, group, unmount } = await show(T7_LINE, { locations: onT7(place), accounts });
    await user.click(group.getByRole('button', { name: '改回預設' }));
    const offer = await screen.findByRole('dialog', { name: '要把現有帳號也搬過去嗎？' });
    expect(within(offer).getByRole('button', { name: '搬移 1 個' })).toBeEnabled();
    unmount();
  });

  it('are left out of it when all of them are there', async () => {
    const { user, group, region, unmount } = await show(T7_LINE, {
      locations: { ...sampleDiskLocations(accounts), locations: [T7], newAccounts: 't7' },
      accounts,
    });
    await user.click(group.getByRole('button', { name: '改回預設' }));
    await waitFor(() => expect(region).toHaveTextContent(DEFAULT_LINE));
    expect(screen.queryByRole('dialog')).toBeNull();
    unmount();
  });
});
