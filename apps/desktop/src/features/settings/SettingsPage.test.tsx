import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { devKeys } from '@/features/plugins/developer/devKeys';
import { storeKeys } from '@/features/store/data/storeKeys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SettingsPage } from './SettingsPage';

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('SettingsPage', () => {
  it('lists the sections beside the current one and moves between them', async () => {
    const { user, router, unmount } = renderWithProviders(<SettingsPage />, {
      route: '/settings/$section',
      path: '/settings/commands',
    });

    expect(await screen.findByRole('heading', { level: 1, name: '設定' })).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: '設定類別' });
    expect(nav).toBeInTheDocument();
    expect(screen.getByRole('link', { name: '終端機指令' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(screen.getByRole('heading', { level: 2, name: '終端機指令' })).toBeInTheDocument();

    await user.click(screen.getByRole('link', { name: '外觀' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/settings/appearance'));
    const title = await screen.findByRole('heading', { level: 2, name: '外觀' });
    // The new section is announced: focus lands on its title.
    await waitFor(() => expect(title).toHaveFocus());
    expect(screen.getByRole('link', { name: '外觀' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('link', { name: '終端機指令' })).not.toHaveAttribute('aria-current');
    unmount();
  });

  it('lists 開發者 for developers, and for everyone while the store is open', async () => {
    const page = { route: '/settings/$section', path: '/settings/general' };
    // The mock reads the store and developer mode from the address, as the browser preview does.
    window.history.replaceState(null, '', '/?store=closed');
    const closed = renderWithProviders(<SettingsPage />, page);
    await waitFor(() => {
      expect(closed.queryClient.getQueryData(devKeys.status)).toBeDefined();
      expect(closed.queryClient.getQueryData(storeKeys.status)).toBeDefined();
    });
    expect(screen.getByRole('link', { name: '一般' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: '開發者' })).toBeNull();
    closed.unmount();

    // Not a developer, but the store is open: the section is where one applies.
    window.history.replaceState(null, '', '/');
    const open = renderWithProviders(<SettingsPage />, page);
    expect(await screen.findByRole('link', { name: '開發者' })).toBeInTheDocument();
    open.unmount();

    window.history.replaceState(null, '', '/?dev=off&store=closed');
    const developer = renderWithProviders(<SettingsPage />, page);
    expect(await screen.findByRole('link', { name: '開發者' })).toBeInTheDocument();
    developer.unmount();
  });
});
