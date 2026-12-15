import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { languageTag } from '@/i18n';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type { StorePluginPage } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useProgressStore } from '../data/installProgress';
import { formatAverage } from '../parts/useStoreFormat';
import { PluginPage } from './PluginPage';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;
type Answer = (method: MethodName, params: unknown, original: Call) => Promise<unknown> | null;
type Spy = { mock: { calls: ReadonlyArray<ReadonlyArray<unknown>> } };

const LOCALE = languageTag('zh-TW');
const NEVER = new Promise<never>(() => {});

afterEach(() => {
  window.history.replaceState(null, '', '/');
  useProgressStore.setState({ bySlug: {} });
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

function callsTo(spy: Spy, method: MethodName): unknown[] {
  return spy.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
}

function failure(code: 'server_unreachable'): Promise<never> {
  return Promise.reject(new DaemonError(apiError(code, `sample failure: ${code}`)));
}

async function samplePage(slug: string): Promise<StorePluginPage> {
  const connection = connectionAt();
  const page = await connection.client.call('store.plugin', { slug, language: 'zh-TW' });
  connection.dispose();
  return page;
}

function renderPage(slug: string, connection = connectionAt()) {
  return renderWithProviders(<PluginPage />, {
    connection,
    route: '/store/$slug',
    path: `/store/${slug}`,
  });
}

/** The plugin's head, named after it, once its name is the page's title. */
async function findHead(name: string, timeout?: number): Promise<HTMLElement> {
  await screen.findByRole('heading', { level: 1, name }, { timeout });
  return screen.getByRole('region', { name });
}

/** One part of the page, by its heading. */
function partOf(title: string): HTMLElement {
  return screen.getByRole('region', { name: title });
}

/** The version numbers under 版本紀錄, newest first. */
function versionsIn(part: HTMLElement): string[] {
  return within(within(part).getByRole('list'))
    .getAllByRole('listitem')
    .map((item) => within(item).getByText(/^\d+\.\d+\.\d+$/).textContent ?? '');
}

/** What a 這個插件會做的事 part lists, one line each. */
function abilitiesIn(part: HTMLElement): string[] {
  return within(part)
    .getAllByRole('listitem')
    .map((item) => item.textContent ?? '');
}

/** One fact in the row under the head, by its label. */
function factOf(label: string): HTMLElement {
  const fact = screen
    .getAllByRole('term')
    .find((term) => term.textContent === label)?.parentElement;
  if (!fact) throw new Error(`no fact labelled ${label}`);
  return fact;
}

describe('a plugin’s page', () => {
  it('stands up while the page is on its way', async () => {
    const connection = connectionAt();
    answerCalls(connection, (method) => (method === 'store.plugin' ? NEVER : null));
    renderPage('team-bridge', connection);
    expect(await screen.findByRole('status')).toHaveTextContent('正在載入插件');
    expect(screen.getByRole('heading', { level: 1, name: '正在載入插件' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '安裝' })).toBeNull();
    expect(screen.getByRole('link', { name: '應用商店' })).toHaveAttribute('href', '/store');
  });

  it('opens with its name, its developer and their identity, and what it is', async () => {
    renderPage('quota-radar');
    const head = await findHead('額度雷達');
    expect(within(head).getByRole('link', { name: 'Claude Manager 團隊' })).toBeInTheDocument();
    expect(within(head).getByRole('img', { name: '開發者：官方' })).toHaveAttribute(
      'tabindex',
      '0',
    );
    expect(
      within(head).getByText('一眼看清每個帳號還剩多少額度，快用完前提醒你。'),
    ).toBeInTheDocument();
  });

  it('sums it up in the row of facts', async () => {
    renderPage('quota-radar');
    await findHead('額度雷達');
    expect(screen.getAllByRole('term').map((term) => term.textContent)).toEqual([
      '1,204 則評分',
      '安裝',
      '種類',
      '類別',
      '開發者',
      '大小',
      '版本',
    ]);
    expect(factOf('1,204 則評分')).toHaveTextContent(/\d\.\d 顆星，1,204 則評分/);
    expect(factOf('安裝')).toHaveTextContent('3.2萬次');
    expect(factOf('種類')).toHaveTextContent('帳號級');
    expect(factOf('類別')).toHaveTextContent('帳號與額度');
    expect(factOf('開發者')).toHaveTextContent('官方');
    expect(factOf('大小')).toHaveTextContent('2.2MB');
    expect(factOf('版本')).toHaveTextContent('1.5.0');
  });

  it('shows its screenshots, each opening larger', async () => {
    const { user } = renderPage('quota-radar');
    await findHead('額度雷達');
    const strip = partOf('「額度雷達」的截圖');
    const shots = within(strip).getAllByRole('button', { name: /^放大第 \d 張截圖，共 5 張$/ });
    expect(shots).toHaveLength(5);
    await waitFor(() => expect(strip.querySelectorAll('img')).toHaveLength(5));
    const [first] = shots;
    if (!first) throw new Error('no screenshot');
    await user.click(first);
    expect(await screen.findByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
  });

  it('introduces it in the developer’s own words, with the app it needs', async () => {
    renderPage('quota-radar');
    await findHead('額度雷達');
    const about = partOf('介紹');
    expect(within(about).getByRole('heading', { name: '你會看到' })).toBeInTheDocument();
    expect(within(about).getByRole('link', { name: '討論區' })).toHaveAttribute(
      'href',
      'https://example.com/quota-radar',
    );
    expect(
      within(about).getByText('需要 Claude Manager 0.1.56 或更新的版本。'),
    ).toBeInTheDocument();
  });

  it('says what it will do, each with the developer’s reason', async () => {
    renderPage('quota-radar');
    await findHead('額度雷達');
    const abilities = partOf('這個插件會做的事');
    const rows = within(abilities).getAllByRole('listitem');
    const expected = [
      [
        '讀取你的帳號、狀態、額度與 Claude 說明檔',
        '用來畫出每個帳號的額度條，並推算什麼時候用完。',
      ],
      ['讀取你的對話內容、把對話標為已讀', '只看標題與時間，找出最花額度的對話。'],
      [
        '用你的帳號開 Claude 對話並傳訊息、整理對話；它開的對話只能讀你挑的資料夾',
        '只在你按下「請 Claude 分析用量」時。',
      ],
      ['傳送通知給你', '額度快用完時提醒你，每個週期最多一次。'],
      ['連線到：usage.example.com', '只傳送額度數字，不含對話內容。'],
    ] as const;
    expect(rows).toHaveLength(expected.length);
    expected.forEach(([sentence, why], index) => {
      expect(rows[index]).toHaveTextContent(sentence);
      expect(rows[index]).toHaveTextContent(why);
    });
    expect(within(abilities).getByText('usage.example.com').tagName).toBe('CODE');
  });

  it('sums up its ratings once, beside the page, as the row of facts does', async () => {
    const { rating } = await samplePage('quota-radar');
    renderPage('quota-radar');
    await findHead('額度雷達');
    const side = screen.getByRole('complementary', { name: '評分、版本與開發者' });
    const ratings = await within(side).findByRole('region', { name: '評分' });
    expect(screen.getAllByRole('region', { name: '評分' })).toHaveLength(1);
    const average = formatAverage(rating.average ?? 0, LOCALE);
    expect(factOf('1,204 則評分')).toHaveTextContent(average);
    expect(await within(ratings).findByText(average)).toBeInTheDocument();
    expect(within(ratings).getByText('1,204 則評分')).toBeInTheDocument();
    const total = rating.stars.reduce((sum, value) => sum + value, 0);
    const percent = new Intl.NumberFormat(LOCALE, { style: 'percent', maximumFractionDigits: 0 });
    const levels = within(within(ratings).getByRole('list', { name: '各星數的比例' })).getAllByRole(
      'listitem',
    );
    expect(levels.map((level) => level.getAttribute('aria-label'))).toEqual(
      [5, 4, 3, 2, 1].map(
        (stars) => `${stars} 顆星：${percent.format((rating.stars[stars - 1] ?? 0) / total)}`,
      ),
    );
  });

  it('puts its comments under the page, counted as the store counts them', async () => {
    const { comments } = await samplePage('quota-radar');
    renderPage('quota-radar');
    await findHead('額度雷達');
    const part = screen.getByRole('region', { name: `留言共 ${comments} 則` });
    expect(part.closest('aside')).toBeNull();
    expect(within(part).getByText(`共 ${comments} 則`)).toBeInTheDocument();
    expect(comments).toBeGreaterThan(0);
  });

  it('puts no 0 beside 留言 when nobody has commented yet', async () => {
    const { comments } = await samplePage('team-bridge');
    renderPage('team-bridge');
    await findHead('團隊通知橋');
    const part = screen.getByRole('region', { name: '留言' });
    expect(await within(part).findByText('還沒有留言')).toBeInTheDocument();
    expect(within(part).queryByText(/共 \d+ 則/)).toBeNull();
    expect(comments).toBe(0);
  });

  it('lists the three newest versions, and every one on 查看全部版本紀錄', async () => {
    const { user } = renderPage('quota-radar');
    await findHead('額度雷達');
    const versions = partOf('版本紀錄');
    expect(versionsIn(versions)).toEqual(['1.5.0', '1.4.4', '1.4.3']);
    const [newest, older] = within(versions).getAllByRole('listitem');
    expect(newest).toHaveTextContent('最新');
    expect(newest).toHaveTextContent('需要 0.1.56 以上');
    expect(older).not.toHaveTextContent('最新');
    await user.click(within(versions).getByRole('button', { name: '查看全部版本紀錄（5 個）' }));
    expect(versionsIn(versions)).toEqual(['1.5.0', '1.4.4', '1.4.3', '1.4.2', '1.4.1']);
    expect(within(versions).queryByRole('button')).toBeNull();
  });

  it('introduces the developer, with a few more of their plugins', async () => {
    const { user } = renderPage('quota-radar');
    const head = await findHead('額度雷達');
    const developer = partOf('開發者');
    expect(within(developer).getByText('Claude Manager 團隊')).toBeInTheDocument();
    expect(within(developer).getByRole('img', { name: '開發者：官方' })).toBeInTheDocument();
    expect(within(developer).getByText('4 個插件 · 平均 4.7 分')).toBeInTheDocument();
    const others = await within(developer).findByRole('list', { name: '同一位開發者' });
    expect(
      within(others)
        .getAllByRole('link')
        .map((link) => [link.textContent, link.getAttribute('href')]),
    ).toEqual([
      ['MCP 一鍵安裝', '/store/mcp-installer'],
      ['代理健康檢查', '/store/proxy-health'],
      ['用量週報', '/store/weekly-usage'],
    ]);
    await user.click(within(head).getByRole('link', { name: 'Claude Manager 團隊' }));
    expect(screen.getByRole('heading', { level: 2, name: '開發者' })).toHaveFocus();
    await user.click(within(others).getByRole('link', { name: 'MCP 一鍵安裝' }));
    expect(await findHead('MCP 一鍵安裝')).toBeInTheDocument();
  });

  it('leaves out 介紹 when the developer wrote no description', async () => {
    renderPage('tab-tidy');
    await findHead('分頁整理');
    expect(screen.queryByRole('heading', { name: '介紹' })).toBeNull();
    expect(screen.getByRole('heading', { name: '這個插件會做的事' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '版本紀錄' })).toBeInTheDocument();
  });

  it('says there are no ratings yet for a plugin nobody rated, and who may rate it', async () => {
    renderPage('mood-themes');
    await findHead('心情主題');
    const ratings = partOf('評分');
    expect(await within(ratings).findByText('安裝過才能評分')).toBeInTheDocument();
    expect(within(ratings).getAllByText('還沒有評分').length).toBeGreaterThan(0);
    expect(within(ratings).queryByRole('button', { name: '查看所有評價' })).toBeNull();
    expect(factOf('評分')).toHaveTextContent('–還沒有評分');
  });

  it('leaves out the screenshot strip when there are none', async () => {
    renderPage('review-checklist');
    await findHead('程式碼審查清單');
    expect(screen.queryByRole('region', { name: '「程式碼審查清單」的截圖' })).toBeNull();
    expect(screen.queryByRole('button', { name: /截圖/ })).toBeNull();
    expect(screen.getByRole('heading', { name: '這個插件會做的事' })).toBeInTheDocument();
  });

  it.each([
    ['quick-actions', '快捷指令', '維護中', '開發者正在更新它，暫時無法安裝。'],
    ['secure-audit', '安全稽核', '需要更新 App', '需要 Claude Manager 9.0.0 或更新的版本。'],
    ['db-browser', '資料庫瀏覽', '不支援這台電腦', '開發者沒有提供這種電腦的版本。'],
  ])('rests 安裝 on the page of %s and says why', async (slug, name, tag, note) => {
    renderPage(slug);
    const head = await findHead(name);
    const button = within(head).getByRole('button', { name: '安裝' });
    expect(button).toBeDisabled();
    expect(button).toHaveAccessibleDescription(expect.stringContaining(note));
    expect(within(head).getByText(tag)).toBeInTheDocument();
    expect(within(head).getByText(note)).toBeInTheDocument();
  });

  it('offers 安裝 for a plugin not installed here, saying it keeps itself up to date', async () => {
    renderPage('team-bridge');
    const head = await findHead('團隊通知橋');
    expect(within(head).getByRole('button', { name: '安裝' })).toBeEnabled();
    expect(within(head).getByText('自動更新')).toBeInTheDocument();
  });

  it('offers 更新 with the new version, and updates in place without the panel', async () => {
    const connection = connectionAt();
    const spy = vi.spyOn(connection.client, 'call');
    const { user } = renderPage('chat-export', connection);
    const head = await findHead('對話匯出');
    expect(within(head).getByText('新版本 2.3.0')).toBeInTheDocument();
    await user.click(within(head).getByRole('button', { name: '更新' }));
    expect(await within(head).findByText('已安裝')).toBeInTheDocument();
    expect(callsTo(spy, 'plugin.update')).toEqual([{ plugin: pluginIdOf('chat-export') }]);
    expect(within(head).queryByText('新版本 2.3.0')).toBeNull();
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('shows 已安裝 for a plugin this computer has, with only 開啟 to press', async () => {
    renderPage('prompt-snippets');
    const head = await findHead('提示詞片語庫');
    expect(within(head).getByText('已安裝')).toBeInTheDocument();
    // 已安裝 itself is nothing to press; beside it, the plugin's own page opens.
    const buttons = within(head).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual(['開啟']);
    expect(within(head).queryByText('自動更新')).toBeNull();
  });

  it('says a plugin isn’t in the store, and leads back to it', async () => {
    const { user, router } = renderPage('no-such-plugin');
    const title = await screen.findByRole('heading', { name: '找不到「no-such-plugin」' });
    expect(title).toBeInTheDocument();
    expect(screen.getByText('請確認名稱是否正確，再試一次。')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: '應用商店' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '回到應用商店' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/store'));
  });

  it('says a plugin the store took down is gone', async () => {
    renderPage('old-plugin');
    const title = await screen.findByRole('heading', { name: '這個插件已經不在商店裡了' });
    expect(title).toBeInTheDocument();
    expect(screen.getByText('它已經無法安裝或評分。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '回到應用商店' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
  });

  it('says calmly that the store can’t be reached, and loads the page on 重試', async () => {
    const connection = connectionAt();
    let isOffline = true;
    answerCalls(connection, (method) =>
      method === 'store.plugin' && isOffline ? failure('server_unreachable') : null,
    );
    const { user } = renderPage('team-bridge', connection);
    const title = await screen.findByRole('heading', { name: '連不上應用商店' }, { timeout: 4000 });
    expect(title).toBeInTheDocument();
    expect(screen.getByText('檢查網路連線後再試一次。')).toBeInTheDocument();
    isOffline = false;
    await user.click(screen.getByRole('button', { name: '重試' }));
    const head = await findHead('團隊通知橋');
    expect(within(head).getByRole('button', { name: '安裝' })).toBeEnabled();
  }, 15_000);

  it('shows what this computer knows of an installed plugin while offline', async () => {
    const online = renderPage('quota-radar');
    await findHead('額度雷達');
    const said = abilitiesIn(partOf('這個插件會做的事'));
    online.unmount();
    const connection = connectionAt('offline');
    const spy = vi.spyOn(connection.client, 'call');
    const { user } = renderPage('quota-radar', connection);
    const head = await findHead('額度雷達', 4000);
    expect(within(head).getByText('Claude Manager 團隊')).toBeInTheDocument();
    expect(within(head).queryByRole('link')).toBeNull();
    expect(within(head).getByText('版本 1.4.2')).toBeInTheDocument();
    expect(within(head).getByRole('button', { name: '更新' })).toBeEnabled();
    expect(screen.getByText('連不上 Claude Manager 伺服器')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '這個插件會做的事' })).toBeInTheDocument();
    expect(abilitiesIn(partOf('這個插件會做的事'))).toEqual(said);
    expect(said.length).toBeGreaterThan(0);
    const asked = callsTo(spy, 'store.plugin').length;
    await user.click(screen.getByRole('button', { name: '重試' }));
    await waitFor(() => expect(callsTo(spy, 'store.plugin').length).toBeGreaterThan(asked));
  }, 15_000);

  it('says the store isn’t open to this member for a plugin not installed here', async () => {
    const connection = connectionAt('closed');
    const spy = vi.spyOn(connection.client, 'call');
    renderPage('team-bridge', connection);
    const title = await screen.findByRole('heading', { name: '插件商店還沒有對你開放' });
    expect(title).toBeInTheDocument();
    expect(screen.getByText('開放後就會出現在 App 裡。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '回到應用商店' })).toBeInTheDocument();
    expect(callsTo(spy, 'store.plugin')).toHaveLength(0);
  });
});
