import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Sidebar } from '@/app/Sidebar';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PluginPage } from './detail/PluginPage';
import { useStoreReach } from './StoreGate';
import { StorePage } from './StorePage';

const REFUSED = '連著另一台電腦時無法這樣做';
const ON_ITS_WAY = '正在載入…';
/** The list of plugins is asked for a second time, a second later, before it is given up. */
const PATIENT = { timeout: 4000 };

/** Turns down the methods that start with one of `kept`, as the shell does in such a window. */
function refusing(...kept: string[]): MockConnection {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (kept.some((start) => method.startsWith(start))) {
      const message = `${method} is left to the app on the other computer`;
      throw new DaemonError(apiError('invalid_request', message, { reason: 'remote_daemon' }));
    }
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return connection;
}

/** Says once neither the store nor the list of plugins has more to say. */
function Known() {
  return useStoreReach().isKnown ? <p>known</p> : null;
}

describe('in a window that shows another computer', () => {
  it('the sidebar has no 「應用商店」', async () => {
    const sidebar = (
      <>
        <Sidebar isHidden={false} />
        <Known />
      </>
    );
    const own = renderWithProviders(sidebar, { path: '/accounts' });
    expect(await screen.findByRole('link', { name: /^應用商店/ })).toBeInTheDocument();
    own.unmount();

    const connection = refusing('store.', 'plugin.');
    const other = renderWithProviders(sidebar, { path: '/accounts', connection });
    await screen.findByText('known', {}, PATIENT);
    expect(screen.getByRole('link', { name: 'SSH 伺服器' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /^應用商店/ })).toBeNull();
    other.unmount();
  });

  it.each([
    ['the store', StorePage, '/store', '/store'],
    ['a plugin', PluginPage, '/store/$slug', '/store/quota-radar'],
  ])('the address of %s leads to the accounts', async (_, Page, route, path) => {
    const { router, unmount } = renderWithProviders(<Page />, {
      connection: refusing('store.', 'plugin.'),
      route,
      path,
      pages: { '/accounts': () => <h1>帳號</h1> },
    });
    expect(await screen.findByRole('heading', { name: '帳號' }, PATIENT)).toBeInTheDocument();
    expect(router.state.location.pathname).toBe('/accounts');
    unmount();
  });
});

describe('with plugins to show, where only the store is refused', () => {
  it('its page says why there is no more of it, instead of loading on', async () => {
    const connection = refusing('store.');
    const { unmount } = renderWithProviders(<StorePage />, {
      connection,
      route: '/store',
      path: '/store',
    });
    expect(await screen.findByText(REFUSED)).toBeInTheDocument();
    expect(await screen.findByText('對話匯出', { selector: 'span[title]' })).toBeInTheDocument();
    expect(screen.queryByText(ON_ITS_WAY)).toBeNull();
    unmount();
  });

  it('so does a plugin’s page, installed here or not', async () => {
    const open = (slug: string) =>
      renderWithProviders(<PluginPage />, {
        connection: refusing('store.'),
        route: '/store/$slug',
        path: `/store/${slug}`,
      });
    const installed = open('quota-radar');
    expect(await screen.findByText(REFUSED)).toBeInTheDocument();
    expect(screen.getByText('版本 1.4.2')).toBeInTheDocument();
    expect(screen.queryByText(ON_ITS_WAY)).toBeNull();
    installed.unmount();

    const other = open('team-bridge');
    expect(await screen.findByText('無法載入這個插件')).toBeInTheDocument();
    expect(screen.getByText(new RegExp(REFUSED))).toBeInTheDocument();
    expect(screen.queryByText('正在載入插件')).toBeNull();
    other.unmount();
  });
});
