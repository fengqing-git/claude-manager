import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { InstalledPlugins, StoreCatalog, StoreCatalogQuery, StoreListing } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useProgressStore } from '../data/installProgress';
import { holdUpdates, PRESSES, pass, pressKey } from '../parts/updateTestKit';
import { useStoreReach } from '../StoreGate';
import { StorePage } from '../StorePage';
import { StoreSidebarItem } from '../StoreSidebarItem';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;
type Answer = (method: MethodName, params: unknown, original: Call) => Promise<unknown> | null;
type Spy = { mock: { calls: ReadonlyArray<ReadonlyArray<unknown>> } };

const NEVER = new Promise<never>(() => {});
const NOTHING: StoreCatalog = { language: 'zh-TW', items: [], next: null, total: 0, featured: [] };

/** Sees every element at once, as if the end of the list were already in view. */
class EndInView {
  private readonly report: IntersectionObserverCallback;

  constructor(report: IntersectionObserverCallback) {
    this.report = report;
  }

  observe(target: Element) {
    const entry = { target, isIntersecting: true } as IntersectionObserverEntry;
    this.report([entry], this as unknown as IntersectionObserver);
  }

  unobserve() {}

  disconnect() {}
}

afterEach(() => {
  window.history.replaceState(null, '', '/');
  vi.unstubAllGlobals();
  useProgressStore.setState({ bySlug: {} });
  toastQueue.clear();
});

/** A quiet mock in the sample store's situation, as `?store=` in the address sets it. */
function connectionAt(flags = ''): MockConnection {
  window.history.replaceState(null, '', flags ? `/?store=${flags}` : '/');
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

function catalogQueries(spy: Spy): StoreCatalogQuery[] {
  return spy.mock.calls
    .filter(([method]) => method === 'store.catalog')
    .map(([, params]) => params as StoreCatalogQuery);
}

function failure(code: 'internal' | 'server_unreachable'): Promise<never> {
  return Promise.reject(new DaemonError(apiError(code, `sample failure: ${code}`)));
}

function renderStore(connection = connectionAt(), path = '/store') {
  return renderWithProviders(<StorePage />, { connection, route: '/store', path });
}

/** The list under its heading, once it shows. */
function findList(heading = '熱門插件', timeout?: number) {
  return screen.findByRole('region', { name: heading }, { timeout });
}

/** A plugin's card in `list`, by the name on it. */
function cardIn(list: HTMLElement, name: string): HTMLElement {
  const card = within(list).getByRole('heading', { level: 3, name }).closest('article');
  if (!card) throw new Error(`no card for ${name}`);
  return card;
}

type User = ReturnType<typeof renderWithProviders>['user'];

/** An installed plugin's line on the 已安裝 tab. */
async function installedRow(name: string): Promise<HTMLElement> {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no line for ${name}`);
  return row;
}

async function chooseFromMenu(user: User, row: HTMLElement, name: string, item: string) {
  await user.click(within(row).getByRole('button', { name: `「${name}」的動作` }));
  await user.click(await screen.findByRole('menuitem', { name: item }));
}

function namesIn(list: HTMLElement): (string | null)[] {
  return within(list)
    .getAllByRole('heading', { level: 3 })
    .map((heading) => heading.textContent);
}

describe('the store’s list', () => {
  it('shows placeholder cards while the first page is on its way', async () => {
    const connection = connectionAt();
    answerCalls(connection, (method) => (method === 'store.catalog' ? NEVER : null));
    renderStore(connection);
    expect(await screen.findByRole('status')).toHaveTextContent('正在載入插件');
    expect(screen.getByRole('heading', { level: 1, name: '應用商店' })).toBeInTheDocument();
    expect(screen.getByRole('radiogroup', { name: '分類' })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: '精選' })).toBeNull();
    expect(screen.queryByRole('region', { name: '熱門插件' })).toBeNull();
    expect(screen.queryByText(/個插件$/)).toBeNull();
  });

  it.each([
    ['額度雷達', 'quota-radar', 'Claude Manager 團隊', '官方', '帳號級'],
    ['團隊通知橋', 'team-bridge', '鏈橋科技', '合作方', 'App 級'],
    ['對話匯出', 'chat-export', '阿哲', '第三方', 'App 級'],
  ])(
    'shows %s with its developer, their identity and what it installs into',
    async (name, slug, developer, tier, kind) => {
      renderStore();
      const card = cardIn(await findList(), name);
      expect(within(card).getByRole('link', { name })).toHaveAttribute('href', `/store/${slug}`);
      expect(within(card).getByText(developer)).toBeInTheDocument();
      expect(within(card).getByRole('img', { name: `開發者：${tier}` })).toHaveTextContent(tier);
      expect(within(card).getByRole('img', { name: kind })).toHaveTextContent(kind);
    },
  );

  it('counts every plugin beside the title and shows the first 24, most installed first', async () => {
    renderStore();
    const list = await findList();
    expect(screen.getByText('30 個插件')).toBeInTheDocument();
    const names = namesIn(list);
    expect(names).toHaveLength(24);
    expect(names.slice(0, 4)).toEqual(['提示詞片語庫', '對話匯出', '翻譯潤稿', '額度雷達']);
    expect(names).not.toContain('心情主題');
  });

  it('sums up a plugin’s summary, rating, installs and size on its card', async () => {
    renderStore();
    const card = cardIn(await findList(), '額度雷達');
    expect(
      within(card).getByText('一眼看清每個帳號還剩多少額度，快用完前提醒你。'),
    ).toBeInTheDocument();
    expect(within(card).getByText(/^\d\.\d 顆星，1,204 則評分$/)).toBeInTheDocument();
    expect(within(card).getByText('3.2 萬 次安裝')).toBeInTheDocument();
    expect(within(card).getByText('2.2 MB')).toBeInTheDocument();
  });

  it('offers 取得, 更新 or 已安裝 by what this computer has', async () => {
    renderStore();
    const list = await findList();
    const get = within(cardIn(list, '團隊通知橋')).getByRole('button', {
      name: '取得「團隊通知橋」',
    });
    expect(get).toHaveTextContent('取得');
    expect(get).toBeEnabled();
    const update = within(cardIn(list, '對話匯出')).getByRole('button', {
      name: '更新「對話匯出」',
    });
    expect(update).toHaveTextContent('更新');
    expect(update).toBeEnabled();
    const installed = cardIn(list, '提示詞片語庫');
    expect(within(installed).getByText('已安裝')).toBeInTheDocument();
    expect(within(installed).queryByRole('button')).toBeNull();
  });

  it.each([
    [
      '快捷指令',
      '維護中',
      '開發者正在更新它，暫時無法安裝。',
      '用一組快捷鍵啟動、停止或切換常用的帳號。',
    ],
    [
      '安全稽核',
      '需要更新 App',
      '需要 Claude Manager 9.0.0 或更新的版本。',
      '檢查帳號的設定與 MCP 伺服器，找出不安全的地方。',
    ],
    [
      '資料庫瀏覽',
      '不支援這台電腦',
      '開發者沒有提供這種電腦的版本。',
      '在帳號裡直接瀏覽 SQLite 與 Postgres 資料表。',
    ],
  ])(
    'rests the button of %s and says why in place of its summary',
    async (name, tag, note, summary) => {
      renderStore();
      const card = cardIn(await findList(), name);
      const button = within(card).getByRole('button', { name: `取得「${name}」` });
      expect(button).toBeDisabled();
      expect(button).toHaveAccessibleDescription(expect.stringContaining(note));
      expect(within(card).getByText(tag)).toBeInTheDocument();
      expect(within(card).getByText(note)).toBeInTheDocument();
      expect(within(card).queryByText(summary)).toBeNull();
    },
  );

  it('opens the install panel from a card, and the card says 已安裝 once it is in', async () => {
    const { user } = renderStore();
    const list = await findList();
    await user.click(
      within(cardIn(list, '團隊通知橋')).getByRole('button', { name: '取得「團隊通知橋」' }),
    );
    const panel = await screen.findByRole('dialog', { name: '安裝「團隊通知橋」' });
    await user.click(await within(panel).findByRole('button', { name: '安裝' }));
    const finish = await within(panel).findByRole('button', { name: '完成' });
    expect(finish).toHaveFocus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const card = cardIn(list, '團隊通知橋');
    expect(within(card).getByText('已安裝')).toBeInTheDocument();
    expect(within(card).queryByRole('button')).toBeNull();
    await waitFor(() =>
      expect(within(card).getByRole('link', { name: '團隊通知橋' })).toHaveFocus(),
    );
  }, 15_000);

  it('shows three of the store’s picks on the featured shelf above the plain list', async () => {
    renderStore();
    const shelf = await screen.findByRole('region', { name: '精選' });
    expect(namesIn(shelf)).toEqual(['額度雷達', '團隊通知橋', '專注計時']);
    for (const eyebrow of ['官方出品', '合作方出品', '人氣之選']) {
      expect(within(shelf).getByText(eyebrow)).toBeInTheDocument();
    }
    expect(within(shelf).getByRole('button', { name: '取得「團隊通知橋」' })).toBeEnabled();
    expect(within(shelf).getByRole('button', { name: '更新「額度雷達」' })).toBeEnabled();
  });

  it('leaves the featured shelf out of a category, even before its plugins arrive', async () => {
    const connection = connectionAt();
    answerCalls(connection, (method, params) =>
      method === 'store.catalog' && (params as StoreCatalogQuery).category ? NEVER : null,
    );
    const { user } = renderStore(connection);
    await screen.findByRole('region', { name: '精選' });
    await user.click(screen.getByRole('radio', { name: '開發工具' }));
    const list = await findList('開發工具');
    expect(screen.queryByRole('region', { name: '精選' })).toBeNull();
    expect(within(list).getByRole('list')).toHaveAttribute('aria-busy', 'true');
  }, 15_000);

  it('leaves the featured shelf out of a search', async () => {
    renderStore(connectionAt(), '/store?q=radar');
    const list = await findList('搜尋結果');
    expect(namesIn(list)).toEqual(['額度雷達']);
    expect(screen.queryByRole('region', { name: '精選' })).toBeNull();
  });

  it('finds plugins as one types, counts them by the results, and Return goes to the first', async () => {
    const { user, router } = renderStore();
    await findList();
    await user.type(screen.getByRole('searchbox', { name: '搜尋插件' }), 'radar');
    const list = await findList('搜尋結果');
    await waitFor(() => expect(namesIn(list)).toEqual(['額度雷達']));
    expect(within(list).getByText('1 個結果')).toBeInTheDocument();
    expect(screen.queryByText('30 個插件')).toBeNull();
    expect(router.state.location.search).toEqual({ q: 'radar' });
    await user.keyboard('{Enter}');
    expect(within(list).getByRole('link', { name: '額度雷達' })).toHaveFocus();
  }, 15_000);

  it('says what a search found nothing for, and 清除搜尋 brings the whole list back', async () => {
    const { user, router } = renderStore();
    await findList();
    const search = screen.getByRole('searchbox', { name: '搜尋插件' });
    await user.type(search, 'zzz');
    const title = await screen.findByRole('heading', { name: '找不到「zzz」相關的插件' });
    const empty = title.parentElement;
    if (!empty) throw new Error('no empty state');
    expect(within(empty).getByText('換個關鍵字再搜尋一次。')).toBeInTheDocument();
    await user.click(within(empty).getByRole('button', { name: '清除搜尋' }));
    expect(await findList()).toBeInTheDocument();
    expect(search).toHaveValue('');
    expect(router.state.location.search).toEqual({});
    expect(screen.getByRole('region', { name: '精選' })).toBeInTheDocument();
  }, 15_000);

  it('narrows the list to the chosen category', async () => {
    const connection = connectionAt();
    const spy = vi.spyOn(connection.client, 'call');
    const { user, router } = renderStore(connection);
    await findList();
    await user.click(screen.getByRole('radio', { name: '外觀主題' }));
    const list = await findList('外觀主題');
    await waitFor(() => expect(namesIn(list)).toEqual(['日夜主題', '配色工坊', '心情主題']));
    expect(within(list).getByText('3 個結果')).toBeInTheDocument();
    expect(screen.queryByText('30 個插件')).toBeNull();
    expect(screen.getByRole('radio', { name: '外觀主題' })).toBeChecked();
    expect(screen.getByRole('radio', { name: '全部' })).not.toBeChecked();
    expect(router.state.location.search).toEqual({ category: 'appearance' });
    expect(catalogQueries(spy).at(-1)).toMatchObject({ category: 'appearance' });
  }, 15_000);

  it('says when a category has nothing yet, and 顯示全部插件 goes back to the whole list', async () => {
    const connection = connectionAt();
    answerCalls(connection, (method, params) =>
      method === 'store.catalog' && (params as StoreCatalogQuery).category === 'appearance'
        ? Promise.resolve(NOTHING)
        : null,
    );
    const { user, router } = renderStore(connection);
    await findList();
    await user.click(screen.getByRole('radio', { name: '外觀主題' }));
    expect(await screen.findByRole('heading', { name: '這個分類還沒有插件' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '商店裡還沒有插件' })).toBeNull();
    expect(router.state.location.search).toEqual({ category: 'appearance' });
    await user.click(screen.getByRole('button', { name: '顯示全部插件' }));
    expect(namesIn(await findList())).toHaveLength(24);
    expect(screen.queryByRole('heading', { name: '這個分類還沒有插件' })).toBeNull();
    expect(screen.getByRole('radio', { name: '全部' })).toBeChecked();
    expect(router.state.location.search).toEqual({});
  }, 15_000);

  it.each([
    ['an empty category', '/store?category=appearance', '顯示全部插件', '這個分類還沒有插件'],
    ['a search with no results', '/store?q=zzz', '清除搜尋', '找不到「zzz」相關的插件'],
  ])(
    'leaves %s as soon as its button is pressed, though the whole list is still on its way',
    async (_from, path, button, title) => {
      const connection = connectionAt();
      let arrive: (() => void) | undefined;
      answerCalls(connection, (method, params, original) => {
        if (method !== 'store.catalog') return null;
        const { q, category } = params as StoreCatalogQuery;
        if (q || category) return Promise.resolve(NOTHING);
        return new Promise((resolve, reject) => {
          arrive = () => void original(method, params).then(resolve, reject);
        });
      });
      const { user } = renderStore(connection, path);
      const empty = (await screen.findByRole('heading', { name: title })).parentElement;
      if (!empty) throw new Error('no empty state');
      await user.click(within(empty).getByRole('button', { name: button }));
      expect(await screen.findByRole('status')).toHaveTextContent('正在載入插件');
      expect(screen.queryByRole('heading', { level: 2 })).toBeNull();
      arrive?.();
      expect(await findList()).toBeInTheDocument();
    },
    15_000,
  );

  it('says the store has no plugins yet while it has none, with nothing to press', async () => {
    renderStore(connectionAt('empty'));
    const title = await screen.findByRole('heading', { name: '商店裡還沒有插件' });
    const empty = title.parentElement;
    if (!empty) throw new Error('no empty state');
    expect(within(empty).getByText('第一批插件上架後會出現在這裡。')).toBeInTheDocument();
    expect(within(empty).queryByRole('button')).toBeNull();
    expect(screen.queryByRole('button', { name: '顯示全部插件' })).toBeNull();
    expect(screen.queryByRole('heading', { name: '這個分類還沒有插件' })).toBeNull();
    expect(screen.queryByRole('radiogroup', { name: '分類' })).toBeNull();
    expect(screen.queryByText('0 個插件')).toBeNull();
  });

  it('goes on saying so whatever is searched for', async () => {
    const connection = connectionAt('empty');
    const spy = vi.spyOn(connection.client, 'call');
    const { user, queryClient } = renderStore(connection);
    await screen.findByRole('heading', { name: '商店裡還沒有插件' });
    await user.type(screen.getByRole('searchbox', { name: '搜尋插件' }), 'zzz');
    await waitFor(() => expect(catalogQueries(spy).at(-1)).toMatchObject({ q: 'zzz' }));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(screen.getByRole('heading', { name: '商店裡還沒有插件' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '找不到「zzz」相關的插件' })).toBeNull();
    expect(catalogQueries(spy)).toHaveLength(2);
  }, 15_000);

  it('finds out that the store has none from a category opened by its address', async () => {
    renderStore(connectionAt('empty'), '/store?category=appearance');
    expect(await screen.findByRole('heading', { name: '商店裡還沒有插件' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '顯示全部插件' })).toBeNull();
  });

  it('explains a list that failed to load, and loads it again on 重試', async () => {
    const connection = connectionAt();
    let failures = 2;
    const spy = answerCalls(connection, (method) => {
      if (method !== 'store.catalog' || failures === 0) return null;
      failures -= 1;
      return failure('internal');
    });
    const { user } = renderStore(connection);
    expect(await screen.findByText('無法載入插件', {}, { timeout: 4000 })).toBeInTheDocument();
    expect(screen.getByText(/發生了未預期的問題/)).toBeInTheDocument();
    expect(catalogQueries(spy)).toHaveLength(2);
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await findList()).toBeInTheDocument();
    expect(catalogQueries(spy)).toHaveLength(3);
    expect(screen.queryByText('無法載入插件')).toBeNull();
  }, 15_000);

  it('says calmly that the store can’t be reached offline, and asks again on 重試', async () => {
    const connection = connectionAt('offline');
    const spy = vi.spyOn(connection.client, 'call');
    const { user } = renderStore(connection);
    const title = await screen.findByRole('heading', { name: '連不上應用商店' }, { timeout: 4000 });
    expect(title).toBeInTheDocument();
    expect(screen.getByText('檢查網路連線後再試一次。')).toBeInTheDocument();
    expect(screen.queryByText('無法載入插件')).toBeNull();
    const asked = catalogQueries(spy).length;
    await user.click(screen.getByRole('button', { name: '重試' }));
    await waitFor(() => expect(catalogQueries(spy).length).toBeGreaterThan(asked));
  }, 15_000);

  it('loads the next page as the end of the list comes into view', async () => {
    vi.stubGlobal('IntersectionObserver', EndInView);
    const connection = connectionAt();
    const spy = vi.spyOn(connection.client, 'call');
    renderStore(connection);
    const list = await findList();
    expect(await within(list).findByRole('heading', { name: '心情主題' })).toBeInTheDocument();
    expect(namesIn(list)).toHaveLength(30);
    expect(catalogQueries(spy).map((query) => query.cursor)).toEqual([undefined, '24']);
  }, 15_000);

  it('shows that more plugins are on their way under the list', async () => {
    vi.stubGlobal('IntersectionObserver', EndInView);
    const connection = connectionAt();
    answerCalls(connection, (method, params) =>
      method === 'store.catalog' && (params as StoreCatalogQuery).cursor ? NEVER : null,
    );
    renderStore(connection);
    const list = await findList();
    expect(await within(list).findByRole('img', { name: '正在載入更多插件' })).toBeInTheDocument();
    expect(namesIn(list)).toHaveLength(24);
  }, 15_000);

  it('keeps the first page when the next fails, with a 重試 of its own', async () => {
    vi.stubGlobal('IntersectionObserver', EndInView);
    const connection = connectionAt();
    let failures = 2;
    answerCalls(connection, (method, params) => {
      if (method !== 'store.catalog' || !(params as StoreCatalogQuery).cursor) return null;
      if (failures === 0) return null;
      failures -= 1;
      return failure('server_unreachable');
    });
    const { user } = renderStore(connection);
    const list = await findList();
    expect(
      await within(list).findByText('沒能載入更多插件', {}, { timeout: 4000 }),
    ).toBeInTheDocument();
    expect(namesIn(list)).toHaveLength(24);
    expect(screen.queryByRole('heading', { name: '連不上應用商店' })).toBeNull();
    await user.click(within(list).getByRole('button', { name: '重試' }));
    expect(await within(list).findByRole('heading', { name: '心情主題' })).toBeInTheDocument();
    expect(within(list).queryByText('沒能載入更多插件')).toBeNull();
  }, 15_000);

  it('shows a plugin once when two pages both list it', async () => {
    vi.stubGlobal('IntersectionObserver', EndInView);
    const connection = connectionAt();
    let last: StoreListing | undefined;
    answerCalls(connection, (method, params, original) => {
      if (method !== 'store.catalog') return null;
      return original(method, params).then((answer) => {
        const page = answer as StoreCatalog;
        if (!(params as StoreCatalogQuery).cursor) {
          last = page.items.at(-1);
          return page;
        }
        return { ...page, items: last ? [last, ...page.items] : page.items };
      });
    });
    renderStore(connection);
    const list = await findList();
    await within(list).findByRole('heading', { name: '心情主題' });
    const names = namesIn(list);
    expect(names).toHaveLength(30);
    expect(names.filter((name) => name === '資料庫瀏覽')).toHaveLength(1);
    expect(names[23]).toBe('資料庫瀏覽');
  }, 15_000);

  it('counts the updates waiting on the 已安裝 tab, which leaves the list', async () => {
    const { user, router } = renderStore();
    await findList();
    const tab = screen.getByRole('radio', { name: /^已安裝.*2 個可更新$/ });
    await user.click(tab);
    await waitFor(() => expect(screen.queryByRole('region', { name: '熱門插件' })).toBeNull());
    expect(tab).toBeChecked();
    expect(screen.queryByText('30 個插件')).toBeNull();
    expect(router.state.location.search).toEqual({ tab: 'installed' });
  }, 15_000);
});

describe('the 已安裝 tab', () => {
  it('counts what this computer has in the header, and its search stays on the tab', async () => {
    const { user, router } = renderStore(connectionAt(), '/store?tab=installed');
    await installedRow('對話匯出');
    expect(screen.getByText('已安裝 5 個')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: '熱門插件' })).toBeNull();

    await user.type(screen.getByRole('searchbox', { name: '搜尋插件' }), '匯出');
    await waitFor(() =>
      expect(screen.queryByText('額度雷達', { selector: 'span[title]' })).toBeNull(),
    );
    expect(await installedRow('對話匯出')).toBeVisible();
    expect(screen.queryByText('已安裝 5 個')).toBeNull();
    expect(router.state.location.search).toEqual({ tab: 'installed', q: '匯出' });
  });

  it('opens a plugin’s store page from its name', async () => {
    const { user, router } = renderStore(connectionAt(), '/store?tab=installed');
    await user.click(
      within(await installedRow('對話匯出')).getByRole('button', {
        name: '在商店查看「對話匯出」',
      }),
    );
    await waitFor(() => expect(router.state.location.pathname).toBe('/store/chat-export'));
  });

  it('sends an empty one to the store’s plugins', async () => {
    const { user, router } = renderStore(connectionAt('none'), '/store?tab=installed');
    await user.click(await screen.findByRole('button', { name: '探索插件' }));
    expect(await findList()).toBeInTheDocument();
    expect(router.state.location.search).toEqual({});
  });

  it('keeps the store’s buttons, the 已安裝 tab and the sidebar’s count in step', async () => {
    const { user } = renderWithProviders(
      <>
        <ul>
          <StoreSidebarItem isCurrent />
        </ul>
        <StorePage />
      </>,
      { connection: connectionAt(), route: '/store', path: '/store' },
    );
    const list = await findList();
    expect(screen.getByRole('link', { name: '應用商店，2 個插件可以更新' })).toBeInTheDocument();

    // Updated from the store: the sidebar counts one fewer and 已安裝 has the new version.
    await user.click(
      within(cardIn(list, '對話匯出')).getByRole('button', { name: '更新「對話匯出」' }),
    );
    await waitFor(() =>
      expect(within(cardIn(list, '對話匯出')).getByText('已安裝')).toBeInTheDocument(),
    );
    expect(screen.getByRole('link', { name: '應用商店，1 個插件可以更新' })).toBeInTheDocument();
    await user.click(screen.getByRole('radio', { name: /^已安裝/ }));
    expect(within(await installedRow('對話匯出')).getByText('2.3.0')).toBeVisible();

    // Updated from 已安裝: nothing is left to count.
    await user.click(
      within(await installedRow('額度雷達')).getByRole('button', { name: '立即更新' }),
    );
    await waitFor(() => expect(screen.getByRole('link', { name: '應用商店' })).toBeInTheDocument());

    // Disabled, it stays installed; uninstalled, the store offers it again.
    await chooseFromMenu(user, await installedRow('代理健康檢查'), '代理健康檢查', '停用');
    await within(await installedRow('代理健康檢查')).findByText(/已停用/);
    await chooseFromMenu(user, await installedRow('提示詞片語庫'), '提示詞片語庫', '解除安裝…');
    const dialog = await screen.findByRole('alertdialog', { name: '解除安裝「提示詞片語庫」？' });
    await user.click(within(dialog).getByRole('button', { name: '解除安裝' }));
    await waitFor(() => expect(screen.getByText('已安裝 4 個')).toBeInTheDocument());

    await user.click(screen.getByRole('radio', { name: '探索' }));
    const again = await findList();
    expect(
      within(cardIn(again, '提示詞片語庫')).getByRole('button', { name: '取得「提示詞片語庫」' }),
    ).toBeEnabled();
    expect(within(cardIn(again, '代理健康檢查')).getByText('已安裝')).toBeInTheDocument();
    expect(within(cardIn(again, '額度雷達')).getByText('已安裝')).toBeInTheDocument();
  }, 20_000);

  it('shows an update started on 已安裝 on the store’s card too, and only while it runs', async () => {
    const connection = connectionAt();
    let finish: (() => void) | undefined;
    answerCalls(connection, (method, params, original) =>
      method === 'plugin.update'
        ? new Promise((resolve, reject) => {
            finish = () => void original(method, params).then(resolve, reject);
          })
        : null,
    );
    const { user } = renderStore(connection, '/store?tab=installed');
    await user.click(
      within(await installedRow('對話匯出')).getByRole('button', { name: '立即更新' }),
    );
    await user.click(screen.getByRole('radio', { name: '探索' }));
    const list = await findList();
    expect(
      within(cardIn(list, '對話匯出')).getByRole('button', { name: '停止更新「對話匯出」' }),
    ).toBeInTheDocument();
    finish?.();
    await waitFor(() =>
      expect(within(cardIn(list, '對話匯出')).getByText('已安裝')).toBeInTheDocument(),
    );
  });

  it('shows an update Claude Manager started by itself on the card too', async () => {
    const connection = connectionAt();
    answerCalls(connection, (method, params, original) =>
      method === 'plugin.list'
        ? original(method, params).then((answer) => {
            const list = answer as InstalledPlugins;
            const plugins = list.plugins.map((plugin) =>
              plugin.slug === 'chat-export' ? { ...plugin, updating: true } : plugin,
            );
            return { ...list, plugins };
          })
        : null,
    );
    renderStore(connection);
    const card = cardIn(await findList(), '對話匯出');
    expect(
      await within(card).findByRole('button', { name: '停止更新「對話匯出」' }),
    ).toBeInTheDocument();
  });
});

describe('an update asked for on a card', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  /** A card with the keyboard on its 「更新」, where time goes by only as the test says. */
  async function showOnUpdate(name = '對話匯出', heading = '熱門插件') {
    const connection = connectionAt();
    const { finish } = holdUpdates(connection);
    const { router, unmount } = renderStore(connection);
    const card = cardIn(await findList(heading), name);
    const update = await within(card).findByRole('button', { name: `更新「${name}」` });
    act(() => update.focus());
    vi.useFakeTimers();
    return {
      unmount,
      update: () => within(card).getByRole('button', { name: `更新「${name}」` }),
      ring: () => within(card).getByRole('button', { name: `停止更新「${name}」` }),
      link: within(card).getByRole('link', { name }),
      place: () => router.history.location.pathname,
      finish: async () => {
        finish();
        await pass(150);
        expect(within(card).getByText('已安裝')).toBeInTheDocument();
      },
    };
  }

  it.each([
    { where: 'in the list', heading: '熱門插件', name: '對話匯出' },
    { where: 'on the featured shelf', heading: '精選', name: '額度雷達' },
  ])('leaves the keyboard on the card once it is in, $where', async ({ heading, name }) => {
    const { update, ring, link, finish, unmount } = await showOnUpdate(name, heading);
    await pressKey(update(), 'Enter');
    expect(ring()).toHaveFocus();
    await finish();
    expect(link).toHaveFocus();
    unmount();
  });

  it('leaves a keyboard alone that has gone elsewhere meanwhile', async () => {
    const { update, finish, unmount } = await showOnUpdate();
    await pressKey(update(), 'Enter');
    const search = screen.getByRole('searchbox', { name: '搜尋插件' });
    act(() => search.focus());
    await finish();
    expect(search).toHaveFocus();
    unmount();
  });

  it('opens no page with a key that was meant for the ring', async () => {
    const { update, link, place, finish, unmount } = await showOnUpdate();
    await pressKey(update(), 'Enter');
    await finish();
    await pressKey(link, 'Enter');
    expect(place()).toBe('/store');
    await pass(600);
    await pressKey(link, 'Enter');
    expect(place()).toBe('/store/chat-export');
    unmount();
  });

  it.each(PRESSES)('goes on when pressed twice in a row by $by', async ({ press }) => {
    const { update, ring, unmount } = await showOnUpdate();
    await press(update());
    await press(ring());
    expect(ring()).toBeInTheDocument();
    unmount();
  });

  it.each(PRESSES)('stops once pressed a moment later by $by, and stays so', async ({ press }) => {
    const { update, ring, unmount } = await showOnUpdate();
    await press(update());
    await pass(600);
    await press(ring());
    await press(update());
    expect(update()).toBeInTheDocument();
    unmount();
  });
});

/** Says once whether the store and what is installed here are both known. */
function Known() {
  const { isKnown } = useStoreReach();
  return isKnown ? <p>known</p> : null;
}

describe('the way to the store', () => {
  it('is in the sidebar while the store is open, saying how many updates wait', async () => {
    renderWithProviders(
      <ul>
        <StoreSidebarItem isCurrent={false} />
      </ul>,
      { connection: connectionAt() },
    );
    const link = await screen.findByRole('link', { name: '應用商店，2 個插件可以更新' });
    expect(link).toHaveAttribute('href', '/store');
    expect(link).toHaveTextContent('應用商店2');
    expect(link).not.toHaveAttribute('aria-current');
  });

  it('is in the sidebar while the store is open with nothing installed', async () => {
    renderWithProviders(
      <ul>
        <StoreSidebarItem isCurrent />
      </ul>,
      { connection: connectionAt('none') },
    );
    const link = await screen.findByRole('link', { name: '應用商店' });
    expect(link).toHaveAttribute('aria-current', 'page');
  });

  it('is not in the sidebar while the store is closed and nothing is installed', async () => {
    renderWithProviders(
      <>
        <ul>
          <StoreSidebarItem isCurrent={false} />
        </ul>
        <Known />
      </>,
      { connection: connectionAt('closed,none') },
    );
    await screen.findByText('known');
    expect(screen.queryByRole('link')).toBeNull();
    expect(screen.queryByRole('listitem')).toBeNull();
  });

  it('sends an old address of the store to the accounts when it has nothing to show', async () => {
    const { router } = renderStore(connectionAt('closed,none'));
    await waitFor(() => expect(router.state.location.pathname).toBe('/accounts'));
    expect(screen.queryByRole('heading', { name: '應用商店' })).toBeNull();
  });

  it('stays in reach while closed if plugins are installed, and says why there is no list', async () => {
    const connection = connectionAt('closed');
    const spy = vi.spyOn(connection.client, 'call');
    renderWithProviders(
      <>
        <ul>
          <StoreSidebarItem isCurrent />
        </ul>
        <StorePage />
      </>,
      { connection, route: '/store', path: '/store' },
    );
    expect(await screen.findByText('應用商店還沒有對你開放')).toBeInTheDocument();
    const link = screen.getByRole('link', { name: '應用商店，2 個插件可以更新' });
    expect(link).toHaveAttribute('aria-current', 'page');
    expect(screen.getByRole('heading', { level: 1, name: '應用商店' })).toBeInTheDocument();
    expect(screen.queryByRole('searchbox')).toBeNull();
    expect(screen.queryByRole('radiogroup', { name: '分類' })).toBeNull();
    expect(catalogQueries(spy)).toHaveLength(0);
  });
});
