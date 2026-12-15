import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { StoreCatalog, StoreCatalogQuery, StoreCatalogSort, StoreListing } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { getCatalogSort, setCatalogSort } from '../data/catalogSort';
import { useProgressStore } from '../data/installProgress';
import { StorePage } from '../StorePage';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;
type Answer = (method: MethodName, params: unknown, original: Call) => Promise<unknown> | null;
type Spy = { mock: { calls: ReadonlyArray<ReadonlyArray<unknown>> } };

afterEach(() => {
  window.history.replaceState(null, '', '/');
  setCatalogSort('popular');
  useProgressStore.setState({ bySlug: {} });
});

function connect(): MockConnection {
  window.history.replaceState(null, '', '/');
  return createMockConnection({ live: false, latency: 0 });
}

/** Lets `answer` take the calls it returns a promise for; the mock answers the rest. */
function answerCalls(connection: MockConnection, answer: Answer) {
  const original = connection.client.call.bind(connection.client) as Call;
  return vi
    .spyOn(connection.client, 'call')
    .mockImplementation(
      ((method: MethodName, params: unknown) =>
        answer(method, params, original) ??
        original(method, params)) as typeof connection.client.call,
    );
}

/** The store's list with one plugin changed by `patch`. */
function withListing(connection: MockConnection, slug: string, patch: Partial<StoreListing>) {
  return answerCalls(connection, (method, params, original) =>
    method === 'store.catalog'
      ? (original(method, params) as Promise<StoreCatalog>).then((catalog) => ({
          ...catalog,
          items: catalog.items.map((item) => (item.slug === slug ? { ...item, ...patch } : item)),
        }))
      : null,
  );
}

function catalogQueries(spy: Spy): StoreCatalogQuery[] {
  return spy.mock.calls
    .filter(([method]) => method === 'store.catalog')
    .map(([, params]) => params as StoreCatalogQuery);
}

function renderStore(connection = connect()) {
  return renderWithProviders(<StorePage />, { connection, route: '/store', path: '/store' });
}

function findList(heading = '熱門插件') {
  return screen.findByRole('region', { name: heading });
}

function cardIn(list: HTMLElement, name: string): HTMLElement {
  const card = within(list).getByRole('heading', { level: 3, name }).closest('article');
  if (!card) throw new Error(`no card for ${name}`);
  return card;
}

function namesIn(list: HTMLElement): string[] {
  return within(list)
    .getAllByRole('heading', { level: 3 })
    .map((heading) => heading.textContent ?? '');
}

/** The first page of the sample store's list in `sort`, as the background service answers. */
async function firstPageIn(sort: StoreCatalogSort): Promise<string[]> {
  const connection = createMockConnection({ live: false, latency: 0 });
  const catalog = await connection.client.call('store.catalog', { sort, language: 'zh-TW' });
  connection.dispose();
  return catalog.items.map((item) => item.name);
}

describe('the order of the store’s list', () => {
  it('lists the most installed first until another order is chosen', async () => {
    const connection = connect();
    const spy = vi.spyOn(connection.client, 'call');
    renderStore(connection);
    const list = await findList();
    expect(screen.getByRole('button', { name: '排序方式：熱門優先' })).toHaveTextContent(
      '熱門優先',
    );
    expect(namesIn(list)).toEqual(await firstPageIn('popular'));
    expect(catalogQueries(spy).map((query) => query.sort)).toEqual(['popular']);
  });

  it.each([
    ['最新上架', 'new', '最新插件'],
    ['評分最高', 'rating', '好評插件'],
  ] as const)(
    'lists by %s from the first page, under a heading that says so',
    async (label, sort, heading) => {
      const expected = await firstPageIn(sort);
      const connection = connect();
      const spy = vi.spyOn(connection.client, 'call');
      const { user } = renderStore(connection);
      await findList();
      await user.click(screen.getByRole('button', { name: '排序方式：熱門優先' }));
      const menu = await screen.findByRole('menu', { name: '排序方式：熱門優先' });
      expect(
        within(menu)
          .getAllByRole('menuitemradio')
          .map((item) => item.textContent),
      ).toEqual(['熱門優先', '最新上架', '評分最高']);
      expect(within(menu).getByRole('menuitemradio', { name: '熱門優先' })).toHaveAttribute(
        'aria-checked',
        'true',
      );
      await user.click(within(menu).getByRole('menuitemradio', { name: label }));
      const list = await findList(heading);
      await waitFor(() => expect(namesIn(list)).toEqual(expected));
      expect(expected).not.toEqual(await firstPageIn('popular'));
      const last = catalogQueries(spy).at(-1);
      expect(last?.sort).toBe(sort);
      expect(last?.cursor).toBeUndefined();
      expect(screen.getByRole('button', { name: `排序方式：${label}` })).toBeInTheDocument();
    },
  );

  it('remembers the order chosen for the next time the store opens', async () => {
    const { user, unmount } = renderStore();
    await findList();
    await user.click(screen.getByRole('button', { name: '排序方式：熱門優先' }));
    await user.click(await screen.findByRole('menuitemradio', { name: '最新上架' }));
    await findList('最新插件');
    expect(localStorage.getItem('cm:store-sort')).toBe('new');
    unmount();

    const connection = connect();
    const spy = vi.spyOn(connection.client, 'call');
    renderStore(connection);
    expect(await findList('最新插件')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '排序方式：最新上架' })).toBeInTheDocument();
    expect(catalogQueries(spy).map((query) => query.sort)).toEqual(['new']);
  });

  it('falls back to its own order when the one kept is not one it knows', () => {
    setCatalogSort('rating');
    localStorage.setItem('cm:store-sort', 'cheapest');
    window.dispatchEvent(new StorageEvent('storage', { key: 'cm:store-sort' }));
    expect(getCatalogSort()).toBe('popular');
  });
});

describe('a card under maintenance', () => {
  it('says the developer’s word on it in place of the summary, as plain text', async () => {
    const connection = connect();
    const note = '正在搬到新的伺服器，<b>週五</b>前恢復。';
    withListing(connection, 'team-bridge', { maintenance: true, maintenanceNote: note });
    renderStore(connection);
    const card = cardIn(await findList(), '團隊通知橋');
    const button = within(card).getByRole('button', { name: '取得「團隊通知橋」' });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription(expect.stringContaining(note));
    expect(within(card).getByText('維護中')).toBeInTheDocument();
    expect(within(card).getByText(note)).toBeInTheDocument();
    expect(card.querySelector('b')).toBeNull();
    expect(within(card).queryByText('開發者正在更新它，暫時無法安裝。')).toBeNull();
    expect(
      within(card).queryByText('協作任務完成或等你決定時，傳到 Slack、飛書或 Teams。'),
    ).toBeNull();
  });

  it('says the app’s own sentence when the developer left none', async () => {
    const connection = connect();
    withListing(connection, 'team-bridge', { maintenance: true, maintenanceNote: null });
    renderStore(connection);
    const card = cardIn(await findList(), '團隊通知橋');
    expect(within(card).getByText('維護中')).toBeInTheDocument();
    expect(within(card).getByText('開發者正在更新它，暫時無法安裝。')).toBeInTheDocument();
  });

  it('shows the note on an installed plugin’s card too, which keeps its button', async () => {
    const connection = connect();
    const note = '正在修正與新版 Claude CLI 的相容問題。';
    withListing(connection, 'quota-radar', { maintenance: true, maintenanceNote: note });
    renderStore(connection);
    const card = cardIn(await findList(), '額度雷達');
    expect(within(card).getByText(note)).toBeInTheDocument();
    expect(card).not.toHaveAttribute('data-paused');
    expect(within(card).getByRole('button', { name: '更新「額度雷達」' })).toBeEnabled();
  });

  it('keeps the summary on a card with no maintenance', async () => {
    renderStore();
    const card = cardIn(await findList(), '團隊通知橋');
    expect(within(card).queryByText('維護中')).toBeNull();
    expect(
      within(card).getByText('協作任務完成或等你決定時，傳到 Slack、飛書或 Teams。'),
    ).toBeInTheDocument();
  });
});
