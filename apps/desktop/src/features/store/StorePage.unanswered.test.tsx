import { act, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { storeKeys } from './data/storeKeys';
import { PluginPage } from './detail/PluginPage';
import { StorePage } from './StorePage';

const NOT_OPEN = '應用商店還沒有對你開放';
const ON_ITS_WAY = '正在載入…';

afterEach(() => {
  vi.useRealTimers();
  window.history.replaceState(null, '', '/');
});

/** Signed in, and the store has not said yet whether it is open to them. */
function unanswered(): MockConnection {
  window.history.replaceState(null, '', '/?store=unanswered');
  return createMockConnection({ live: false, latency: 0 });
}

function renderStore(connection = unanswered()) {
  return renderWithProviders(<StorePage />, { connection, route: '/store', path: '/store' });
}

function renderPlugin(slug: string) {
  return renderWithProviders(<PluginPage />, {
    connection: unanswered(),
    route: '/store/$slug',
    path: `/store/${slug}`,
  });
}

type Rendered = ReturnType<typeof renderWithProviders>;

function answers({ queryClient }: Rendered, open: boolean): void {
  const status = { open, isAnswered: true, installable: true };
  act(() => queryClient.setQueryData(storeKeys.status, status));
}

const settled = ({ queryClient }: Rendered) =>
  waitFor(() => expect(queryClient.isFetching()).toBe(0));

describe('before the store has said whether it is open, as right after signing in', () => {
  it('its page shows what is installed here and that the rest is on its way', async () => {
    const store = renderStore();
    expect(await screen.findByText(ON_ITS_WAY)).toBeInTheDocument();
    expect(await screen.findByText('對話匯出', { selector: 'span[title]' })).toBeInTheDocument();
    await settled(store);
    expect(screen.queryByText(NOT_OPEN)).toBeNull();

    answers(store, false);
    expect(await screen.findByText(NOT_OPEN)).toBeInTheDocument();
    expect(screen.queryByText(ON_ITS_WAY)).toBeNull();

    answers(store, true);
    expect(await screen.findByRole('searchbox')).toBeInTheDocument();
    expect(screen.queryByText(NOT_OPEN)).toBeNull();
    store.unmount();
  });

  it('an installed plugin’s page shows what this computer knows, and the rest once it is open', async () => {
    const page = renderPlugin('quota-radar');
    expect(await screen.findByText('版本 1.4.2')).toBeInTheDocument();
    expect(screen.getByText(ON_ITS_WAY)).toBeInTheDocument();
    await settled(page);
    expect(screen.queryByText(NOT_OPEN)).toBeNull();

    answers(page, true);
    expect(await screen.findByRole('region', { name: '版本紀錄' })).toBeInTheDocument();
    expect(screen.queryByText(ON_ITS_WAY)).toBeNull();
    page.unmount();
  });

  it('the page of one not installed here waits, and says the store is closed only once it is', async () => {
    const page = renderPlugin('team-bridge');
    expect((await screen.findAllByText('正在載入插件')).length).toBeGreaterThan(0);
    await settled(page);
    expect(screen.queryByRole('heading', { name: NOT_OPEN })).toBeNull();

    answers(page, false);
    expect(await screen.findByRole('heading', { name: NOT_OPEN })).toBeInTheDocument();
    page.unmount();
  });

  it('it is looked at again every minute, until it has', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const connection = unanswered();
    const call = vi.spyOn(connection.client, 'call');
    const looks = () => call.mock.calls.filter(([method]) => method === 'store.status').length;
    const store = renderStore(connection);
    await screen.findByText(ON_ITS_WAY);
    expect(looks()).toBe(1);
    await act(() => vi.advanceTimersByTimeAsync(61_000));
    expect(looks()).toBe(2);

    answers(store, false);
    await act(() => vi.advanceTimersByTimeAsync(180_000));
    expect(looks()).toBe(2);
    store.unmount();
  });

  it('a look lost with the connection is made up for, and the store opens', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    let isLost = true;
    connection.client.call = (async (method: string, params: unknown) => {
      if (isLost && method === 'store.status') {
        throw new DaemonError(apiError('disconnected', 'the connection to the daemon was lost'));
      }
      return call(method as never, params as never);
    }) as typeof connection.client.call;
    const store = renderStore(connection);
    expect(await screen.findByText(ON_ITS_WAY)).toBeInTheDocument();
    await settled(store);
    expect(screen.getByText(ON_ITS_WAY)).toBeInTheDocument();

    isLost = false;
    await act(() => vi.advanceTimersByTimeAsync(61_000));
    expect(await screen.findByRole('searchbox')).toBeInTheDocument();
    store.unmount();
  });
});
