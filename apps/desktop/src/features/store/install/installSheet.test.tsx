import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { HOME, ids } from '@/ipc/mock/fixtures';
import type { ErrorCode, PluginAbilities, PluginPreview } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useProgressStore } from '../data/installProgress';
import { PluginPage } from '../detail/PluginPage';
import { PRESSES, pass, pressKey } from '../parts/updateTestKit';
import { InstallSheet } from './InstallSheet';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;
type Answer = (method: MethodName, params: unknown, original: Call) => Promise<unknown> | null;
type Spy = { mock: { calls: ReadonlyArray<ReadonlyArray<unknown>> } };

const NEVER = new Promise<never>(() => {});

afterEach(() => {
  vi.useRealTimers();
  window.history.replaceState(null, '', '/');
  useProgressStore.setState({ bySlug: {} });
  toastQueue.clear();
});

/** A mock in the sample store's situation, as `?store=` in the address sets it. */
function connectionAt(flags = '', latency = 0): MockConnection {
  window.history.replaceState(null, '', flags ? `/?store=${flags}` : '/');
  return createMockConnection({ live: false, latency });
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

/** Keeps each package document the panel is handed, in order. */
function keepPreviews(connection: MockConnection) {
  const previews: PluginPreview[] = [];
  const spy = answerCalls(connection, (method, params, original) =>
    method === 'plugin.preview'
      ? original(method, params).then((answer) => {
          previews.push(answer as PluginPreview);
          return answer;
        })
      : null,
  );
  return { spy, previews };
}

/** An install asked for goes on until it is stopped. */
function holdInstalls(connection: MockConnection) {
  let stop = () => {};
  return answerCalls(connection, (method) => {
    if (method === 'plugin.install') {
      return new Promise((_, reject) => {
        stop = () => reject(failure('cancelled'));
      });
    }
    if (method === 'plugin.cancel') {
      stop();
      return Promise.resolve(null);
    }
    return null;
  });
}

function callsTo(spy: Spy, method: MethodName): unknown[] {
  return spy.mock.calls.filter(([name]) => name === method).map(([, params]) => params);
}

function failure(code: ErrorCode): DaemonError {
  return new DaemonError(apiError(code, `sample failure: ${code}`));
}

/** The panel on its own and open, as a card or a page opens it. */
function renderSheet(slug: string, name: string, connection = connectionAt()) {
  const onOpenChange = vi.fn();
  const rendered = renderWithProviders(
    <InstallSheet slug={slug} name={name} isOpen onOpenChange={onOpenChange} />,
    { connection },
  );
  return { ...rendered, onOpenChange };
}

/** A plugin's page, whose 安裝 opens the panel. */
async function renderPage(slug: string, name: string, connection = connectionAt()) {
  const rendered = renderWithProviders(<PluginPage />, {
    connection,
    route: '/store/$slug',
    path: `/store/${slug}`,
  });
  await screen.findByRole('heading', { level: 1, name }, { timeout: 3000 });
  return { ...rendered, head: screen.getByRole('region', { name }) };
}

/** Until 停止安裝, just come where 安裝 was or the other way round, takes a press as its own. */
const untilSettled = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 700)));

function findPanel(name: string) {
  return screen.findByRole('dialog', { name: `安裝「${name}」` });
}

/** The panel once it says what the plugin will do. */
async function findReadyPanel(name: string): Promise<HTMLElement> {
  const panel = await findPanel(name);
  await within(panel).findByText('安裝後，它會：', {}, { timeout: 3000 });
  return panel;
}

/** The footer's own 關閉, beside the header's ✕ of the same name. */
function footerClose(panel: HTMLElement): HTMLElement | undefined {
  return within(panel)
    .getAllByRole('button', { name: '關閉' })
    .find((button) => button.textContent === '關閉');
}

describe('the install panel', () => {
  it('keeps the list’s name while it reads the package document', async () => {
    const connection = connectionAt();
    answerCalls(connection, (method) => (method === 'plugin.preview' ? NEVER : null));
    renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findPanel('團隊通知橋');
    expect(within(panel).getByRole('status')).toHaveTextContent('正在讀取插件資訊');
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
    expect(footerClose(panel)).toBeDefined();
  });

  it('says once what an app plugin will do, then offers one button and no accounts', async () => {
    renderSheet('team-bridge', '團隊通知橋');
    const panel = await findReadyPanel('團隊通知橋');
    expect(within(panel).getByText('鏈橋科技')).toBeInTheDocument();
    expect(within(panel).getByRole('img', { name: '開發者：合作方' })).toBeInTheDocument();
    expect(within(panel).getByText('· 版本 2.0.1')).toBeInTheDocument();
    const sees = within(panel).getByRole('region', { name: '看得到' });
    expect(within(sees).getByText('讀取你的協作專案與任務')).toBeInTheDocument();
    expect(within(sees).getByText('只讀任務的標題與狀態。')).toBeInTheDocument();
    const does = within(panel).getByRole('region', { name: '會做' });
    expect(within(does).getByText('傳送通知給你')).toBeInTheDocument();
    const connects = within(panel).getByRole('region', { name: '會連線到' });
    expect(within(connects).getByText('hooks.slack.com')).toBeInTheDocument();
    expect(within(connects).getByText('open.feishu.cn')).toBeInTheDocument();
    expect(within(connects).getByText('把通知送到你設定的 Slack 頻道。')).toBeInTheDocument();
    expect(within(connects).queryByText(/連線到：/)).toBeNull();
    expect(within(panel).getByText('已通過審核，並由 Claude Manager 簽章')).toBeInTheDocument();
    expect(within(panel).getByText('之後可以在「已安裝」移除')).toBeInTheDocument();
    expect(within(panel).getByRole('button', { name: '安裝' })).toBeEnabled();
    expect(within(panel).getByRole('button', { name: '取消' })).toBeEnabled();
    expect(within(panel).queryByRole('region', { name: '安裝到哪些帳號' })).toBeNull();
    expect(within(panel).queryByRole('checkbox')).toBeNull();
  });

  it('says what the package document allows, not what the store page claims', async () => {
    const connection = connectionAt();
    const abilities: PluginAbilities = {
      sees: [],
      does: [{ scope: 'notify', host: null, text: '只在任務完成時提醒你', why: null }],
      connects: [],
    };
    answerCalls(connection, (method, params, original) =>
      method === 'plugin.preview'
        ? original(method, params).then((answer) => ({ ...(answer as PluginPreview), abilities }))
        : null,
    );
    renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findReadyPanel('團隊通知橋');
    expect(within(panel).getByText('只在任務完成時提醒你')).toBeInTheDocument();
    expect(within(panel).queryByText('讀取你的協作專案與任務')).toBeNull();
    expect(within(panel).queryByRole('region', { name: '看得到' })).toBeNull();
    expect(within(panel).queryByRole('region', { name: '會連線到' })).toBeNull();
  });

  it('asks which accounts an account plugin goes to, and won’t start with none', async () => {
    const { user } = renderSheet('mcp-installer', 'MCP 一鍵安裝');
    const panel = await findReadyPanel('MCP 一鍵安裝');
    const accounts = within(panel).getByRole('region', { name: '安裝到哪些帳號' });
    const boxes = within(accounts).getAllByRole('checkbox');
    expect(boxes).toHaveLength(4);
    for (const box of boxes) expect(box).not.toBeChecked();
    const install = within(panel).getByRole('button', { name: '安裝' });
    expect(install).toBeDisabled();
    expect(install).toHaveAccessibleDescription('先選要安裝的帳號');
    expect(within(accounts).getByText('已停止的帳號會在下次啟動時裝好。')).toBeInTheDocument();
    await user.click(within(accounts).getByRole('button', { name: '全選' }));
    for (const box of boxes) expect(box).toBeChecked();
    const installAll = within(panel).getByRole('button', { name: '安裝到 4 個帳號' });
    expect(installAll).toBeEnabled();
    expect(installAll).not.toHaveAccessibleDescription();
    expect(within(panel).queryByText('先選要安裝的帳號')).toBeNull();
    expect(within(panel).getByText('之後可以在「已安裝」移除')).toBeInTheDocument();
    await user.click(within(accounts).getByRole('button', { name: '全不選' }));
    for (const box of boxes) expect(box).not.toBeChecked();
    expect(within(panel).getByRole('button', { name: '安裝' })).toBeDisabled();
    expect(within(panel).getByText('先選要安裝的帳號')).toBeInTheDocument();
  });

  it('installs an account plugin to the accounts chosen, and 完成 closes it', async () => {
    const connection = connectionAt();
    const { spy, previews } = keepPreviews(connection);
    const { user, onOpenChange } = renderSheet('mcp-installer', 'MCP 一鍵安裝', connection);
    const panel = await findReadyPanel('MCP 一鍵安裝');
    await user.click(within(panel).getByRole('checkbox', { name: /^Work/ }));
    await user.click(within(panel).getByRole('button', { name: '安裝到 1 個帳號' }));
    const finish = await within(panel).findByRole('button', { name: '完成' });
    expect(within(panel).getByText('「MCP 一鍵安裝」已安裝')).toBeInTheDocument();
    expect(within(panel).getByText('已裝到 1 個帳號。')).toBeInTheDocument();
    expect(finish).toHaveFocus();
    expect(callsTo(spy, 'plugin.install')).toEqual([
      { slug: 'mcp-installer', package: previews[0]?.package, accounts: [ids.work], folders: [] },
    ]);
    await user.keyboard('{Enter}');
    expect(onOpenChange).toHaveBeenCalledWith(false);
  }, 15_000);

  it('asks which shared folders the conversations it opens may read, by the accounts chosen', async () => {
    const connection = connectionAt();
    const { spy, previews } = keepPreviews(connection);
    const { user } = renderSheet('review-checklist', '程式碼審查清單', connection);
    const panel = await findReadyPanel('程式碼審查清單');
    const folders = within(panel).getByRole('region', { name: '它開的對話可以讀取哪些資料夾' });
    expect(within(folders).queryByRole('checkbox')).toBeNull();
    expect(
      within(folders).getByText('選好帳號後，這裡會列出與它們共用的資料夾。'),
    ).toBeInTheDocument();
    await user.click(within(panel).getByRole('checkbox', { name: /^Work/ }));
    expect(
      within(folders)
        .getAllByRole('checkbox')
        .map((box) => box.getAttribute('aria-label')),
    ).toEqual([
      '~/Developer/app',
      '~/Developer/legacy-api，已變更',
      '~/Developer/website',
      '~/Research/papers',
      '/Volumes/Archive/old-site，磁碟未連接',
    ]);
    expect(
      within(folders).getByText('不勾選資料夾，它就無法開啟對話；之後也可以在「已安裝」挑選。'),
    ).toBeInTheDocument();
    await user.click(within(folders).getByRole('checkbox', { name: '~/Developer/app' }));
    await user.click(within(folders).getByRole('checkbox', { name: '~/Developer/website' }));
    expect(
      within(folders).getByText('對話只會讀取這些資料夾，不會修改檔案、執行指令或連上網路。'),
    ).toBeInTheDocument();
    // Personal shares notes and the app with it; without Work, the website goes.
    await user.click(within(panel).getByRole('checkbox', { name: /^Personal/ }));
    expect(within(folders).getByRole('checkbox', { name: '~/Documents/notes' })).not.toBeChecked();
    await user.click(within(panel).getByRole('checkbox', { name: /^Work/ }));
    expect(within(folders).queryByRole('checkbox', { name: '~/Developer/website' })).toBeNull();
    expect(within(folders).getByRole('checkbox', { name: '~/Developer/app' })).toBeChecked();
    await user.click(within(panel).getByRole('button', { name: '安裝到 1 個帳號' }));
    expect(await within(panel).findByRole('button', { name: '完成' })).toBeInTheDocument();
    expect(callsTo(spy, 'plugin.install')).toEqual([
      {
        slug: 'review-checklist',
        package: previews[0]?.package,
        accounts: [ids.personal],
        folders: [`${HOME}/Developer/app`],
      },
    ]);
    const installed = await connection.client.call('plugin.list', null);
    expect(installed.plugins.find((plugin) => plugin.slug === 'review-checklist')?.folders).toEqual(
      [`${HOME}/Developer/app`],
    );
  }, 15_000);

  it('lets at most 16 folders be picked', async () => {
    const connection = connectionAt();
    // Work shares 5 folders already; 12 more make 17.
    for (let index = 0; index < 12; index += 1) {
      await connection.client.call('folder.add', {
        path: `${HOME}/Projects/p${String(index).padStart(2, '0')}`,
        instances: [ids.work],
        replace: false,
      });
    }
    const { user } = renderSheet('review-checklist', '程式碼審查清單', connection);
    const panel = await findReadyPanel('程式碼審查清單');
    await user.click(within(panel).getByRole('checkbox', { name: /^Work/ }));
    const folders = within(panel).getByRole('region', { name: '它開的對話可以讀取哪些資料夾' });
    const boxes = within(folders).getAllByRole('checkbox');
    expect(boxes).toHaveLength(17);
    for (const box of boxes.slice(0, 16)) await user.click(box);
    expect(boxes[16]).toBeDisabled();
    expect(within(folders).getByText('最多可以選 16 個資料夾。')).toBeInTheDocument();
    await user.click(boxes[0] as HTMLElement);
    expect(boxes[16]).toBeEnabled();
  }, 15_000);

  it('installs an app plugin with one press', async () => {
    const connection = connectionAt();
    const { spy, previews } = keepPreviews(connection);
    const { user } = renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    expect(await within(panel).findByText('「團隊通知橋」已安裝')).toBeInTheDocument();
    expect(within(panel).getByText('它已經在執行。')).toBeInTheDocument();
    expect(within(panel).getByRole('button', { name: '完成' })).toHaveFocus();
    expect(callsTo(spy, 'plugin.install')).toEqual([
      { slug: 'team-bridge', package: previews[0]?.package, accounts: [], folders: [] },
    ]);
  });

  it('holds while it installs, and 停止安裝 goes back to what the plugin will do', async () => {
    const connection = connectionAt();
    const spy = holdInstalls(connection);
    const { user, onOpenChange } = renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    const stopButton = await within(panel).findByRole('button', { name: '停止安裝' });
    expect(stopButton).toHaveFocus();
    expect(within(panel).getByRole('progressbar', { name: '正在下載' })).toBeInTheDocument();
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
    expect(within(panel).queryByRole('button', { name: '取消' })).toBeNull();
    const overlay = panel.closest('[data-modal-overlay]');
    if (!(overlay instanceof HTMLElement)) throw new Error('no overlay');
    await user.click(overlay);
    expect(onOpenChange).not.toHaveBeenCalled();
    await untilSettled();
    await user.click(stopButton);
    const again = await within(panel).findByRole('button', { name: '安裝' });
    expect(callsTo(spy, 'plugin.cancel')).toEqual([{ slug: 'team-bridge' }]);
    expect(again).toBeEnabled();
    expect(again).toHaveFocus();
    expect(within(panel).getByText('安裝後，它會：')).toBeInTheDocument();
    expect(within(panel).queryByText(/無法安裝/)).toBeNull();
    expect(within(panel).queryByText('操作已取消')).toBeNull();
  });

  /** The panel with the keyboard on 安裝, where time goes by only as the test says. */
  async function showOnInstall(connection: MockConnection) {
    const { unmount } = renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findReadyPanel('團隊通知橋');
    const install = () => within(panel).getByRole('button', { name: '安裝' });
    const stop = () => within(panel).getByRole('button', { name: '停止安裝' });
    act(() => install().focus());
    vi.useFakeTimers();
    return { install, stop, unmount };
  }

  it.each(PRESSES)('goes on when 安裝 is pressed twice in a row by $by', async ({ press }) => {
    const connection = connectionAt();
    holdInstalls(connection);
    const { install, stop, unmount } = await showOnInstall(connection);
    await press(install());
    await press(stop());
    expect(stop()).toBeInTheDocument();
    unmount();
  });

  it.each(PRESSES)('stops once pressed a moment later by $by, and stays so', async ({ press }) => {
    const connection = connectionAt();
    holdInstalls(connection);
    const { install, stop, unmount } = await showOnInstall(connection);
    await press(install());
    await pass(600);
    await press(stop());
    await press(install());
    expect(install()).toBeInTheDocument();
    unmount();
  });

  it('takes a quick second press as no yes to what a build published meanwhile does', async () => {
    const connection = connectionAt('conflict');
    const spy = vi.spyOn(connection.client, 'call');
    const { install, unmount } = await showOnInstall(connection);
    await pressKey(install(), 'Enter');
    expect(screen.getByText('這個插件剛發布了新版本')).toBeInTheDocument();
    await pressKey(install(), 'Enter');
    expect(callsTo(spy, 'plugin.install')).toHaveLength(1);
    await pass(600);
    await pressKey(install(), 'Enter');
    expect(callsTo(spy, 'plugin.install')).toHaveLength(2);
    unmount();
  });

  it('shows how far an install has come, and 停止安裝 stops it there', async () => {
    const connection = connectionAt('', 1);
    const spy = vi.spyOn(connection.client, 'call');
    const { user, head } = await renderPage('team-bridge', '團隊通知橋', connection);
    await user.click(within(head).getByRole('button', { name: '安裝' }));
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    expect(await within(panel).findByRole('progressbar', { name: '正在下載' })).toBeInTheDocument();
    expect(await within(panel).findByText(/／1\.5 MB$/)).toBeInTheDocument();
    await untilSettled();
    await user.click(within(panel).getByRole('button', { name: '停止安裝' }));
    expect(
      await within(panel).findByRole('button', { name: '安裝' }, { timeout: 3000 }),
    ).toBeEnabled();
    expect(callsTo(spy, 'plugin.cancel')).toEqual([{ slug: 'team-bridge' }]);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(within(head).getByRole('button', { name: '安裝' })).toBeEnabled();
    expect(within(head).queryByText('已安裝')).toBeNull();
  }, 15_000);

  it('explains a failed install, with 重試 beside 關閉', async () => {
    const connection = connectionAt('installFail');
    const spy = vi.spyOn(connection.client, 'call');
    const { user } = renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    expect(await within(panel).findByText('無法安裝「團隊通知橋」')).toBeInTheDocument();
    expect(
      within(panel).getByText(
        '插件的套件沒有通過檢查。它可能在傳送途中損壞或被改動，所以沒有安裝任何東西。請稍後再試。',
      ),
    ).toBeInTheDocument();
    expect(footerClose(panel)).toHaveFocus();
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
    await user.click(within(panel).getByRole('button', { name: '重試' }));
    await waitFor(() => expect(callsTo(spy, 'plugin.install')).toHaveLength(2));
    expect(await within(panel).findByText('無法安裝「團隊通知橋」')).toBeInTheDocument();
  });

  it('explains a package document it couldn’t read, and reads it again on 重試', async () => {
    const connection = connectionAt();
    let failures = 1;
    const spy = answerCalls(connection, (method) => {
      if (method !== 'plugin.preview' || failures === 0) return null;
      failures -= 1;
      return Promise.reject(failure('internal'));
    });
    const { user } = renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findPanel('團隊通知橋');
    expect(await within(panel).findByText('無法取得這個插件的安裝資訊')).toBeInTheDocument();
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
    await user.click(within(panel).getByRole('button', { name: '重試' }));
    expect(await within(panel).findByText('安裝後，它會：')).toBeInTheDocument();
    expect(callsTo(spy, 'plugin.preview')).toHaveLength(2);
  });

  it('says a plugin Claude Manager stopped can’t be installed, and why', async () => {
    renderSheet('team-bridge', '團隊通知橋', connectionAt('blocked'));
    const panel = await findPanel('團隊通知橋');
    expect(await within(panel).findByText('Claude Manager 已停用這個插件')).toBeInTheDocument();
    expect(
      within(panel).getByText('這個版本會讓部分帳號無法啟動，已暫停提供。'),
    ).toBeInTheDocument();
    expect(within(panel).queryByText('安裝後，它會：')).toBeNull();
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
    expect(footerClose(panel)).toBeDefined();
  });

  it('says this build of the app can’t install plugins', async () => {
    renderSheet('team-bridge', '團隊通知橋', connectionAt('notInstallable'));
    const panel = await findPanel('團隊通知橋');
    expect(
      await within(panel).findByText('這個版本的 Claude Manager 不能安裝插件'),
    ).toBeInTheDocument();
    expect(within(panel).getByText('請更新 Claude Manager 後再試一次。')).toBeInTheDocument();
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
  });

  it.each([
    ['secure-audit', '安全稽核', '需要更新 App', '需要 Claude Manager 9.0.0 或更新的版本。'],
    ['db-browser', '資料庫瀏覽', '不支援這台電腦', '開發者沒有提供這種電腦的版本。'],
  ])('says why %s can’t be installed on this computer', async (slug, name, title, note) => {
    renderSheet(slug, name);
    const panel = await findPanel(name);
    expect(await within(panel).findByText(title)).toBeInTheDocument();
    expect(within(panel).getByText(note)).toBeInTheDocument();
    expect(within(panel).queryByText('安裝後，它會：')).toBeNull();
    expect(within(panel).queryByRole('button', { name: '安裝' })).toBeNull();
  });

  it('shows what a build published meanwhile does, then installs that one', async () => {
    const connection = connectionAt('conflict');
    const { spy, previews } = keepPreviews(connection);
    const { user } = renderSheet('team-bridge', '團隊通知橋', connection);
    const panel = await findReadyPanel('團隊通知橋');
    expect(within(panel).getByText('· 版本 2.0.1')).toBeInTheDocument();
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    expect(await within(panel).findByText('這個插件剛發布了新版本')).toBeInTheDocument();
    expect(within(panel).getByText('下面是新版本會做的事。')).toBeInTheDocument();
    expect(within(panel).getByText('· 版本 2.0.2')).toBeInTheDocument();
    const again = within(panel).getByRole('button', { name: '安裝' });
    expect(again).toHaveFocus();
    await untilSettled();
    await user.click(again);
    expect(await within(panel).findByText('「團隊通知橋」已安裝')).toBeInTheDocument();
    const [first, second] = previews;
    expect(first?.package).not.toBe(second?.package);
    expect(callsTo(spy, 'plugin.install')).toEqual([
      { slug: 'team-bridge', package: first?.package, accounts: [], folders: [] },
      { slug: 'team-bridge', package: second?.package, accounts: [], folders: [] },
    ]);
  }, 15_000);

  it('closes on Escape and gives the keyboard back to 安裝', async () => {
    const { user, head } = await renderPage('team-bridge', '團隊通知橋');
    await user.click(within(head).getByRole('button', { name: '安裝' }));
    await findReadyPanel('團隊通知橋');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // react-aria gives the keyboard back a frame after the panel has gone.
    await waitFor(() => expect(within(head).getByRole('button', { name: '安裝' })).toHaveFocus());
  }, 15_000);

  it('gives the keyboard to the page’s title once the plugin it opened from is in', async () => {
    const { user, head } = await renderPage('team-bridge', '團隊通知橋');
    await user.click(within(head).getByRole('button', { name: '安裝' }));
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    await user.click(await within(panel).findByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(within(head).getByText('已安裝')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole('heading', { level: 1, name: '團隊通知橋' })).toHaveFocus(),
    );
  }, 15_000);

  it('still says so when an install fails after its panel was closed', async () => {
    const connection = connectionAt();
    let fail = () => {};
    answerCalls(connection, (method) =>
      method === 'plugin.install'
        ? new Promise((_, reject) => {
            fail = () => reject(failure('plugin_package_invalid'));
          })
        : null,
    );
    const { user, head } = await renderPage('team-bridge', '團隊通知橋', connection);
    await user.click(within(head).getByRole('button', { name: '安裝' }));
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    await within(panel).findByRole('button', { name: '停止安裝' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    fail();
    expect(await screen.findByText('無法安裝「團隊通知橋」')).toBeInTheDocument();
    expect(screen.getByText('插件的套件沒有通過檢查')).toBeInTheDocument();
    expect(await within(head).findByRole('button', { name: '安裝' })).toBeEnabled();
  }, 15_000);

  it('says nothing more when an install left running is stopped from the page', async () => {
    const connection = connectionAt('', 1);
    const spy = vi.spyOn(connection.client, 'call');
    const { user, head } = await renderPage('team-bridge', '團隊通知橋', connection);
    await user.click(within(head).getByRole('button', { name: '安裝' }));
    const panel = await findReadyPanel('團隊通知橋');
    await user.click(within(panel).getByRole('button', { name: '安裝' }));
    await within(panel).findByRole('button', { name: '停止安裝' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    const ring = await within(head).findByRole('button', { name: '停止安裝「團隊通知橋」' });
    await user.click(ring);
    expect(
      await within(head).findByRole('button', { name: '安裝' }, { timeout: 3000 }),
    ).toBeEnabled();
    expect(callsTo(spy, 'plugin.cancel')).toEqual([{ slug: 'team-bridge' }]);
    expect(screen.queryByText('無法安裝「團隊通知橋」')).toBeNull();
    expect(toastQueue.visibleToasts).toHaveLength(0);
  }, 15_000);
});
