import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import {
  answerDisks,
  missingFor,
  placesWith,
  T7,
} from '@/features/accounts/disk/missingDiskTestKit';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DiskUsageGroup } from './DiskUsageGroup';

describe('disk usage', () => {
  it('shows each account, the shared parts, and the total', async () => {
    const { unmount } = renderWithProviders(<DiskUsageGroup />);
    const group = await screen.findByRole('region', { name: '磁碟用量' });
    // While measuring: the accounts with placeholders, nothing for the shared parts yet.
    expect(within(group).getByText('正在計算…')).toBeVisible();
    expect(within(group).queryByText('沙箱基底映像')).not.toBeInTheDocument();

    expect(await within(group).findByText(/^共 \d/, {}, { timeout: 3000 })).toBeVisible();
    expect(within(group).queryByText('正在計算…')).not.toBeInTheDocument();
    expect(within(group).getByText('Work')).toBeInTheDocument();
    expect(within(group).getByText('11.9 GB')).toBeInTheDocument();
    expect(within(group).getByText('沙箱基底映像')).toBeInTheDocument();
    // Nothing waits to be erased, so that part isn't listed.
    expect(within(group).queryByText('正在刪除的資料')).not.toBeInTheDocument();
    unmount();
  });

  it('names the disk of an account that is on another one', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    answerDisks(connection, () => placesWith(undefined, [ids.work]));
    const { unmount } = renderWithProviders(<DiskUsageGroup />, { connection });
    const place = await screen.findByTitle(T7);
    expect(place).toHaveTextContent('· T7');
    expect(place.parentElement).toHaveTextContent('Work· T7');
    expect(await screen.findByText('11.9 GB', {}, { timeout: 3000 })).toBeVisible();
    expect(screen.getAllByTitle(T7)).toHaveLength(1);
    unmount();
  });

  it('says why in place of the size while that disk is missing', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    answerDisks(connection, () => placesWith(missingFor(), [ids.work]));
    const { unmount } = renderWithProviders(<DiskUsageGroup />, { connection });
    expect(await screen.findByText('磁碟未連接')).toBeVisible();
    await screen.findByText(/^共 \d/, {}, { timeout: 3000 });
    expect(screen.queryByText('11.9 GB')).toBeNull();
    unmount();
  });
});
