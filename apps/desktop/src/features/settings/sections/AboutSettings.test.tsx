import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AboutSettings } from './AboutSettings';

function renderAbout() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const view = renderWithProviders(<AboutSettings />, { connection });
  return { ...view, host: connection.host };
}

describe('About and diagnostics', () => {
  it('shows the open source licenses', async () => {
    const { user, host, unmount } = renderAbout();
    const open = vi.spyOn(host, 'openLicenses');
    expect(await screen.findByText('開放原始碼授權')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '顯示授權' }));
    expect(open).toHaveBeenCalledTimes(1);
    unmount();
  });

  it('says when the licenses could not be opened', async () => {
    const { user, host, unmount } = renderAbout();
    vi.spyOn(host, 'openLicenses').mockRejectedValue(
      new DaemonError(apiError('internal', 'could not open the license texts')),
    );
    const external = vi.spyOn(host, 'openExternal');
    await user.click(await screen.findByRole('button', { name: '顯示授權' }));
    expect(await screen.findByText('無法開啟開放原始碼授權')).toBeInTheDocument();
    expect(external).not.toHaveBeenCalled();
    unmount();
  });
});
