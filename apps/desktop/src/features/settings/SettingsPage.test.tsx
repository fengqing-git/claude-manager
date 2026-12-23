import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { grantKeys } from '@/features/grants/useGrants';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { devKeys } from '@/features/plugins/developer/devKeys';
import { storeKeys } from '@/features/store/data/storeKeys';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SettingsPage } from './SettingsPage';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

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

  it('lists 授權紀錄 once a plugin asked to let someone operate this computer', async () => {
    const page = { route: '/settings/$section', path: '/settings/general' };
    const { connection, queryClient, unmount } = renderWithProviders(<SettingsPage />, page);
    await waitFor(() => expect(queryClient.getQueryData(grantKeys.log)).toEqual([]));
    expect(screen.queryByRole('link', { name: '授權紀錄' })).toBeNull();
    act(() => connection.scenarios.grants('log'));
    expect(await screen.findByRole('link', { name: '授權紀錄' })).toBeInTheDocument();
    unmount();

    // Opened from elsewhere, it is listed with nothing in it too.
    const opened = renderWithProviders(<SettingsPage />, { ...page, path: '/settings/grants' });
    expect(await screen.findByRole('heading', { level: 2, name: '授權紀錄' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: '授權紀錄' })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: '還沒有紀錄' })).toBeInTheDocument();
    opened.unmount();
  });

  it('keeps the selection on its section when another one appears above it', async () => {
    // Every row is ten pixels high.
    const layout = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockImplementation(function (this: HTMLElement) {
        const row = this.closest('li');
        const above = row ? [...(row.parentElement?.children ?? [])].indexOf(row) : 0;
        return { top: above * 10 } as DOMRect;
      });
    const page = { route: '/settings/$section', path: '/settings/about' };
    const { connection, unmount } = renderWithProviders(<SettingsPage />, page);
    const about = await screen.findByRole('link', { name: '關於與診斷' });
    const nav = screen.getByRole('navigation', { name: '設定類別' });
    const marker = nav.querySelector<HTMLElement>(':scope > [aria-hidden]');
    const place = () => within(nav).getAllByRole('link').indexOf(about) * 10;
    expect(marker?.style.getPropertyValue('--selection-y')).toBe(`${place()}px`);

    const before = place();
    act(() => connection.scenarios.grants('log'));
    await screen.findByRole('link', { name: '授權紀錄' });
    expect(place()).toBeGreaterThan(before);
    expect(marker?.style.getPropertyValue('--selection-y')).toBe(`${place()}px`);
    unmount();
    layout.mockRestore();
  });

  it('lists 開發者 for developers, and for everyone while the store is open', async () => {
    const page = { route: '/settings/$section', path: '/settings/general' };
    // Not a developer, but the store is open: the section is where one applies.
    const open = renderWithProviders(<SettingsPage />, page);
    expect(await screen.findByRole('link', { name: '開發者' })).toBeInTheDocument();
    open.unmount();

    // The mock reads the store and developer mode from the address, as the browser preview does.

    window.history.replaceState(null, '', '/?dev=off&store=closed');
    const developer = renderWithProviders(<SettingsPage />, page);
    expect(await screen.findByRole('link', { name: '開發者' })).toBeInTheDocument();
    developer.unmount();
  });

  it('lists 插件 and 開發者 while the store isn’t open to the member, once it said so', async () => {
    window.history.replaceState(null, '', '/?store=closed&plugins=empty');
    const page = { route: '/settings/$section', path: '/settings/general' };
    const closed = renderWithProviders(<SettingsPage />, page);
    expect(await screen.findByRole('link', { name: '開發者' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: '插件' })).toBeInTheDocument();
    closed.unmount();

    // It reads as closed as well with nobody signed in, and before the store ever answered.
    for (const access of ['signedOut', 'checking', 'unknown'] as const) {
      const connection = createMockConnection({ live: false, latency: 0 });
      const status = await connection.client.call('plugin.devStatus', null);
      const original = connection.client.call.bind(connection.client) as Call;
      const answer: Call = async (method, params) =>
        method === 'plugin.devStatus' ? { ...status, access } : original(method, params);
      vi.spyOn(connection.client, 'call').mockImplementation(
        answer as typeof connection.client.call,
      );
      const { queryClient, unmount } = renderWithProviders(<SettingsPage />, {
        ...page,
        connection,
      });
      await waitFor(() => {
        expect(queryClient.getQueryData(devKeys.status)).toMatchObject({ access });
        expect(queryClient.getQueryData(storeKeys.status)).toMatchObject({ open: false });
      });
      expect(screen.getByRole('link', { name: '一般' })).toBeInTheDocument();
      expect(screen.queryByRole('link', { name: '開發者' })).toBeNull();
      expect(screen.queryByRole('link', { name: '插件' })).toBeNull();
      unmount();
    }
  });
});

describe('in a window that shows another computer', () => {
  function show(section: string) {
    return renderWithProviders(
      <LinkedWindowProvider value={mockLinkedWindow('Ada')}>
        <SettingsPage />
      </LinkedWindowProvider>,
      { route: '/settings/$section', path: `/settings/${section}` },
    );
  }

  it('leaves out what is this computer’s: language, opening at login, the theme, voice', async () => {
    const general = show('general');
    const launch = vi.spyOn(general.connection.host, 'getLaunchAtLogin');
    // The rest of the section is the other computer's.
    expect(await screen.findByRole('switch', { name: '選單列圖示' })).toBeInTheDocument();
    expect(screen.queryByText('語言')).toBeNull();
    expect(screen.queryByRole('switch', { name: '登入時開啟' })).toBeNull();
    expect(screen.queryByRole('link', { name: '語音輸入' })).toBeNull();
    expect(launch).not.toHaveBeenCalled();
    general.unmount();

    const appearance = show('appearance');
    expect(await screen.findByRole('heading', { level: 2, name: '外觀' })).toBeInTheDocument();
    expect(screen.queryByText('主題')).toBeNull();
    appearance.unmount();
  });

  it('leaves out what always fails there: updates, licenses, a restart of the service', async () => {
    const view = show('about');
    expect(
      await screen.findByRole('heading', { level: 2, name: '關於與診斷' }),
    ).toBeInTheDocument();
    expect(screen.queryByText('更新')).toBeNull();
    expect(screen.getByRole('button', { name: '顯示記錄' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^重新啟動/ })).toBeNull();
    expect(screen.queryByText('開放原始碼授權')).toBeNull();
    view.unmount();
  });
});
