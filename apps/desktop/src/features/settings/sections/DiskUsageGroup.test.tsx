import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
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
});
