import { waitFor } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import type { MenuRequest } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useMenuActions } from './useMenuActions';

function MenuActions() {
  useMenuActions();
  return null;
}

function renderMenu() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const menu: { send?: (request: MenuRequest) => void } = {};
  vi.spyOn(connection.host, 'onMenuAction').mockImplementation((listener) => {
    menu.send = listener;
    return () => {
      menu.send = undefined;
    };
  });
  const rendered = renderWithProviders(<MenuActions />, {
    connection,
    path: '/accounts',
    route: '/accounts',
  });
  return { ...rendered, menu };
}

it('opens 設定 › 手機 from the menu bar extra’s phone remote rows', async () => {
  const { router, menu, unmount } = renderMenu();
  await waitFor(() => expect(menu.send).toBeDefined());
  menu.send?.({ action: 'openPhoneSettings' });
  await waitFor(() => expect(router.state.location.pathname).toBe('/settings/phone'));
  unmount();
});

it('opens 協作 from the menu bar extra’s tasks that need the person and their notification', async () => {
  const { router, menu, unmount } = renderMenu();
  await waitFor(() => expect(menu.send).toBeDefined());
  menu.send?.({ action: 'openTeam' });
  await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
  expect(router.state.location.search).toMatchObject({ tab: 'chat' });
  unmount();
});
