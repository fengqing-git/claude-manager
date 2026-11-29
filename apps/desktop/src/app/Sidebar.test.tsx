import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AppLayout } from './AppLayout';
import { Sidebar } from './Sidebar';
import { SIDEBAR_ID } from './SidebarToggle';
import { getUiPreferences, setUiPreferences } from './uiPreferences';

afterEach(() => setUiPreferences({ sidebarCollapsed: false }));

describe('the sidebar', () => {
  it('lets keys pressed on an account row reach the app shortcuts', async () => {
    const { user, unmount } = renderWithProviders(<AppLayout />, { path: '/accounts' });
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    const row = await within(nav).findByRole('link', { name: /Work，claude1/ });
    const reached = vi.fn();
    window.addEventListener('keydown', reached);
    row.focus();
    await user.keyboard('{Control>}{Shift>}t{/Shift}{/Control}');
    window.removeEventListener('keydown', reached);
    expect(reached).toHaveBeenCalledWith(expect.objectContaining({ code: 'KeyT' }));
    unmount();
  });

  it('hides completely and comes back, remembering the choice', async () => {
    const { user, container, unmount } = renderWithProviders(<AppLayout />, { path: '/accounts' });
    const nav = await screen.findByRole('navigation', { name: '側邊欄' });
    await within(nav).findByRole('link', { name: /Work，claude1/ });
    const sidebar = container.querySelector(`#${SIDEBAR_ID}`);

    const hide = screen.getByRole('button', { name: '隱藏側邊欄' });
    expect(hide).toHaveAttribute('aria-expanded', 'true');
    expect(hide).toHaveAttribute('aria-controls', SIDEBAR_ID);
    expect(screen.getByRole('separator', { name: '調整側邊欄寬度' })).toBeInTheDocument();
    await user.click(hide);
    expect(getUiPreferences().sidebarCollapsed).toBe(true);

    // Out of reach entirely: no rows, no edge to drag; the toggle beside the window buttons stays.
    expect(sidebar).toHaveAttribute('inert');
    expect(screen.queryByRole('navigation', { name: '側邊欄' })).toBeNull();
    expect(screen.queryByRole('separator', { name: '調整側邊欄寬度' })).toBeNull();
    const show = screen.getByRole('button', { name: '顯示側邊欄' });
    expect(show).toHaveAttribute('aria-expanded', 'false');

    await user.click(show);
    expect(getUiPreferences().sidebarCollapsed).toBe(false);
    expect(sidebar).not.toHaveAttribute('inert');
    expect(screen.getByRole('navigation', { name: '側邊欄' })).toBeInTheDocument();
    expect(screen.getByRole('separator', { name: '調整側邊欄寬度' })).toBeInTheDocument();
    unmount();
  });

  it('hands focus to the other toggle from the keyboard, and follows the shortcut', async () => {
    const { user, unmount } = renderWithProviders(<AppLayout />, { path: '/accounts' });
    const hide = await screen.findByRole('button', { name: '隱藏側邊欄' });
    hide.focus();
    await user.keyboard('{Enter}');
    const show = screen.getByRole('button', { name: '顯示側邊欄' });
    await waitFor(() => expect(show).toHaveFocus());

    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.getByRole('button', { name: '隱藏側邊欄' })).toHaveFocus());

    await user.keyboard('{Control>}{Meta>}s{/Meta}{/Control}');
    expect(getUiPreferences().sidebarCollapsed).toBe(true);
    await waitFor(() => expect(show).toHaveFocus());
    await user.keyboard('{Control>}{Meta>}s{/Meta}{/Control}');
    expect(getUiPreferences().sidebarCollapsed).toBe(false);
    unmount();
  });

  it('ends with the signed-in person, who leads to the account settings', async () => {
    const { unmount } = renderWithProviders(<Sidebar isHidden={false} />, {
      path: '/settings/general',
    });
    const profile = await screen.findByRole('link', { name: 'Zoe，會員' });
    expect(profile).toHaveAttribute('href', '/settings/account');
    // One line: the picture and the name, with nothing after it.
    expect(profile).toHaveTextContent(/^Z?Zoe$/);
    // Every settings page belongs to it now that 「設定」 has no item of its own.
    expect(profile).toHaveAttribute('aria-current', 'page');
    expect(screen.queryByRole('link', { name: '設定' })).toBeNull();
    unmount();
  });
});
