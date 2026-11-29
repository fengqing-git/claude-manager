import { screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getUiPreferences, setUiPreferences } from '@/app/uiPreferences';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LocationBanner } from './LocationBanner';
import { shouldMoveToApplications } from './useAppLocation';

const TEXT = 'Claude Manager 要移到「應用程式」資料夾才能自動更新';

afterEach(() => setUiPreferences({ locationBannerDismissed: false }));

async function quietConnection() {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('instance.list', null);
  return connection;
}

/** The banner, which a button takes away and brings back, as a new launch would. */
function Remountable() {
  const [isShown, setShown] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setShown((shown) => !shown)}>
        remount
      </button>
      {isShown && <LocationBanner />}
    </>
  );
}

describe('where the app runs from', () => {
  it('needs moving only when it can’t update there and moving it can work', () => {
    const base = {
      path: '/Applications/Claude Manager.app',
      applications: null,
      settle: 'manual' as const,
    };
    const movable = { applications: '/Applications/Claude Manager.app', settle: 'move' as const };
    expect(shouldMoveToApplications(null)).toBe(false);
    expect(shouldMoveToApplications({ ...base, isTranslocated: false, isWritable: true })).toBe(
      false,
    );
    expect(shouldMoveToApplications({ ...base, isTranslocated: false, isWritable: false })).toBe(
      false,
    );
    expect(
      shouldMoveToApplications({ ...base, ...movable, isTranslocated: true, isWritable: true }),
    ).toBe(true);
    expect(
      shouldMoveToApplications({ ...base, ...movable, isTranslocated: false, isWritable: false }),
    ).toBe(true);
    expect(
      shouldMoveToApplications({ ...base, ...movable, isTranslocated: false, isWritable: true }),
    ).toBe(false);
  });
});

describe('the location banner', () => {
  it('stays away while the app runs from the Applications folder, or the shell can’t tell', async () => {
    const connection = await quietConnection();
    const location = vi.spyOn(connection.host, 'appLocation');
    const { unmount } = renderWithProviders(<LocationBanner />, { connection });
    await waitFor(() => expect(location).toHaveBeenCalled());
    expect(screen.queryByText(TEXT)).toBeNull();
    unmount();

    const failing = await quietConnection();
    failing.scenarios.appUpdate('readOnlyLocation');
    const refused = vi.spyOn(failing.host, 'appLocation').mockRejectedValue(new Error('no'));
    const again = renderWithProviders(<LocationBanner />, { connection: failing });
    await waitFor(() => expect(refused).toHaveBeenCalledTimes(1));
    expect(screen.queryByText(TEXT)).toBeNull();
    again.unmount();
  });

  it('offers moving a translocated app, and stays closed once closed', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    const { user, unmount } = renderWithProviders(<Remountable />, { connection });
    const banner = (await screen.findByText(TEXT)).closest('[role="status"]');
    if (!(banner instanceof HTMLElement)) throw new Error('no banner');

    await user.click(within(banner).getByRole('button', { name: '移動…' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '要把 Claude Manager 移到「應用程式」資料夾嗎？',
    });
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());

    await user.click(within(banner).getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByText(TEXT)).toBeNull());
    expect(getUiPreferences().locationBannerDismissed).toBe(true);
    await user.click(screen.getByRole('button', { name: 'remount' }));
    await user.click(screen.getByRole('button', { name: 'remount' }));
    expect(screen.queryByText(TEXT)).toBeNull();
    unmount();
  });

  it('goes away once the app is moved', async () => {
    const connection = await quietConnection();
    connection.scenarios.appUpdate('readOnlyLocation');
    const { user, unmount } = renderWithProviders(<LocationBanner />, { connection });
    await user.click(await screen.findByRole('button', { name: '移動…' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '移動並重新開啟' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    await waitFor(() => expect(screen.queryByText(TEXT)).toBeNull());
    expect(getUiPreferences().locationBannerDismissed).toBe(false);
    unmount();
  });
});
