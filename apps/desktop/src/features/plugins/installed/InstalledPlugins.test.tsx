import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { DaemonEvent, InstalledPlugins as InstalledList, InstalledPlugin } from '@/ipc/types';
import { clips } from '@/test/cssRules';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './InstalledPlugins';
import rowCss from './InstalledRow.module.css?raw';

/** The mock reads which plugins to start with from the address, as the browser preview does. */
function startWith(mode: 'all' | 'empty') {
  window.history.replaceState(null, '', `/?plugins=${mode}`);
}

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

async function pluginRow(name: string) {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

type User = ReturnType<typeof renderWithProviders>['user'];

async function chooseFromMenu(user: User, row: HTMLElement, name: string, item: string) {
  await user.click(within(row).getByRole('button', { name: `「${name}」的動作` }));
  await user.click(await screen.findByRole('menuitem', { name: item }));
}

/** A mock daemon whose `plugin.list` answers are changed by `edit` first. */
function connectionWithList(edit: (list: InstalledList) => InstalledList) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    const answer = await call(method as never, params as never);
    return method === 'plugin.list' ? edit(answer as InstalledList) : answer;
  }) as typeof connection.client.call;
  return connection;
}

/** A mock daemon the test speaks for: `answers` come first, and `tell` sends an event. */
function connectionTelling(answers: Record<string, () => unknown> = {}) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const { client } = connection;
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = client.subscribe.bind(client);
  client.subscribe = (listener) => {
    listeners.add(listener);
    const stop = subscribe(listener);
    return () => {
      listeners.delete(listener);
      stop();
    };
  };
  const call = client.call.bind(client);
  client.call = (async (method: string, params: unknown) => {
    const answer = answers[method];
    return answer ? answer() : call(method as never, params as never);
  }) as typeof client.call;
  const tell = (event: DaemonEvent) =>
    act(() => {
      for (const listener of [...listeners]) listener(event);
    });
  /** `plugin.changed` with the plugin `slug` as `change` makes it. */
  const tellOf = async (slug: string, change: Partial<InstalledPlugin>) => {
    const list = (await call('plugin.list', null)) as InstalledList;
    const plugins = list.plugins.map((item) =>
      item.slug === slug ? { ...item, ...change } : item,
    );
    tell({ event: 'plugin.changed', data: { ...list, plugins } });
  };
  return { connection, tell, tellOf };
}

describe('InstalledPlugins', () => {
  it('lists app and account plugins with their version, where they run and what needs doing', async () => {
    const { unmount } = renderWithProviders(<InstalledPlugins />);
    expect(await screen.findByRole('heading', { name: 'App 級' })).toBeVisible();
    expect(screen.getByRole('heading', { name: '帳號級' })).toBeVisible();

    const exporter = await pluginRow('對話匯出');
    expect(within(exporter).getByText('阿哲')).toBeVisible();
    expect(within(exporter).getByText('版本 2.2.4，有新版本 2.3.0')).toBeInTheDocument();
    expect(within(exporter).getByText('有新版本')).toBeVisible();
    expect(within(exporter).getByText('2.3.0 會在背景自動更新')).toBeVisible();
    expect(within(exporter).getByText('整個 App')).toBeVisible();
    expect(within(exporter).getByText('第三方')).toBeVisible();

    const radar = await pluginRow('額度雷達');
    expect(within(radar).getByText('2 個帳號')).toBeVisible();
    expect(within(radar).getByText(/Work、Research/)).toBeVisible();
    expect(within(radar).getByText('官方')).toBeVisible();

    const polish = await pluginRow('翻譯潤稿');
    expect(within(polish).getByText('維護中')).toBeVisible();
    expect(
      screen.getByText('解除安裝後，插件的資料保留 7 天，可以還原；帳號裡的對話與檔案不受影響。'),
    ).toBeVisible();
    unmount();
  });

  it('updates a plugin from the line under it, then shows the new version', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const exporter = await pluginRow('對話匯出');
    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    await waitFor(() => expect(within(exporter).queryByText('有新版本')).toBeNull());
    expect(within(exporter).getByText('2.3.0')).toBeVisible();
    expect(within(exporter).queryByText('2.2.4')).toBeNull();
    unmount();
  });

  it('says why an update failed, keeps the version in use, and still says so when opened again', async () => {
    startWith('all');
    const connection = createMockConnection({ live: false, latency: 0 });
    const first = renderWithProviders(<InstalledPlugins />, { connection });
    const timer = await pluginRow('專注計時');
    await first.user.click(within(timer).getByRole('button', { name: '立即更新' }));
    expect(await within(timer).findByText(/沒能更新到 2\.1\.0，仍在使用 2\.0\.1/)).toBeVisible();
    expect(within(timer).getByText('新版本沒能啟動。')).toBeVisible();
    expect(within(timer).getByRole('button', { name: '再試一次' })).toBeVisible();
    // The daemon keeps it until an update installs, so there is nothing to dismiss.
    expect(within(timer).queryByRole('button', { name: '關閉' })).toBeNull();
    first.unmount();

    const second = renderWithProviders(<InstalledPlugins />, { connection });
    const again = await pluginRow('專注計時');
    expect(within(again).getByText('新版本沒能啟動。')).toBeVisible();
    expect(within(again).getByText('剛剛', { selector: 'time' })).toBeVisible();
    second.unmount();
  });

  it('keeps an update that failed earlier under its plugin until trying again installs it', async () => {
    startWith('all');
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const preview = await pluginRow('連結預覽');
    expect(within(preview).getByText(/沒能更新到 1\.3\.2，仍在使用 1\.2\.6/)).toBeVisible();
    expect(within(preview).getByText('新版本一跑就出錯，已換回原本的版本。')).toBeVisible();
    const when = within(preview).getByText('3 小時前', { selector: 'time' });
    expect(when).toHaveAttribute('dateTime');
    expect(when).toHaveAttribute('title');

    await user.click(within(preview).getByRole('button', { name: '再試一次' }));
    await waitFor(() => expect(within(preview).queryByText(/沒能更新到/)).toBeNull());
    expect(within(preview).getByText('1.3.2')).toBeVisible();
    expect(within(preview).queryByText('有新版本')).toBeNull();
    unmount();
  });

  it.each([
    ['was updated by itself', { version: '2.3.0', update: null }],
    ['was replaced by another build of its version', { build: 9_999, update: null }],
    ['is offered a newer version', { update: { version: '2.4.0', build: 9_999 } }],
  ])('says no more that an update failed once the plugin %s', async (_, since) => {
    startWith('all');
    const { connection, tellOf } = connectionTelling({
      'plugin.update': () => {
        throw new DaemonError(apiError('unavailable', 'the store does not answer'));
      },
    });
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    expect(await within(exporter).findByText(/沒能更新到 2\.3\.0，仍在使用 2\.2\.4/)).toBeVisible();

    await tellOf('chat-export', { maintenance: true });
    expect(await within(exporter).findByText('維護中')).toBeVisible();
    expect(within(exporter).getByText(/沒能更新到 2\.3\.0/)).toBeVisible();
    await tellOf('chat-export', since);
    await waitFor(() => expect(within(exporter).queryByText(/沒能更新到/)).toBeNull());
    unmount();
  });

  it('shows how far an update Claude Manager started by itself is, and stops it', async () => {
    startWith('all');
    const cancel = vi.fn(() => null);
    const { connection, tell, tellOf } = connectionTelling({ 'plugin.cancel': cancel });
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    const name = '正在更新到 2.3.0';
    expect(within(exporter).getByRole('button', { name: '立即更新' })).toBeVisible();

    await tellOf('chat-export', { updating: true });
    const bar = await within(exporter).findByRole('progressbar', { name });
    expect(bar).toHaveAttribute('aria-valuetext', '準備中');
    expect(within(exporter).queryByRole('button', { name: '立即更新' })).toBeNull();
    expect(within(exporter).queryByText('有新版本')).toBeNull();
    const half = { phase: 'downloading', receivedBytes: 1, totalBytes: 2 } as const;
    tell({ event: 'plugin.progress', data: { slug: 'chat-export', ...half } });
    expect(bar).toHaveAttribute('aria-valuenow', '50');

    await user.click(within(exporter).getByRole('button', { name: '取消' }));
    expect(cancel).toHaveBeenCalledOnce();
    await tellOf('chat-export', {});
    expect(await within(exporter).findByRole('button', { name: '立即更新' })).toBeVisible();
    expect(within(exporter).queryByRole('progressbar')).toBeNull();

    await tellOf('chat-export', { updating: true });
    const again = await within(exporter).findByRole('progressbar', { name });
    expect(again).not.toHaveAttribute('aria-valuenow');
    unmount();
  });

  it('offers to try again only where it can help, and reads reasons it does not know as unexpected', async () => {
    startWith('all');
    const reasons = new Map([
      ['link-preview', 'needsNewerApp'],
      ['chat-export', 'aNewerReason'],
    ]);
    const connection = connectionWithList((list) => ({
      ...list,
      plugins: list.plugins.map((plugin) => {
        const reason = reasons.get(plugin.slug);
        if (!reason || !plugin.update) return plugin;
        const failedUpdate = { ...plugin.update, at: new Date().toISOString(), reason };
        return { ...plugin, failedUpdate } as InstalledList['plugins'][number];
      }),
    }));
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });

    const preview = await pluginRow('連結預覽');
    expect(
      within(preview).getByText('這個版本需要較新的 Claude Manager，先更新 App 就能裝。'),
    ).toBeVisible();
    expect(within(preview).queryByRole('button', { name: '再試一次' })).toBeNull();

    const exporter = await pluginRow('對話匯出');
    expect(within(exporter).getByText('出了點意外，詳情寫在記錄裡。')).toBeVisible();
    expect(within(exporter).getByRole('button', { name: '再試一次' })).toBeVisible();
    await user.click(within(exporter).getByRole('button', { name: '查看記錄' }));
    expect(await screen.findByRole('dialog', { name: '「對話匯出」的記錄' })).toBeVisible();
    unmount();
  });

  it('says when updates were last checked, and nothing before the first check', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const checked = await screen.findByText('2 小時前', { selector: 'time' });
    expect(checked.parentElement).toHaveTextContent('上次檢查：2 小時前');
    const exporter = await pluginRow('對話匯出');
    await chooseFromMenu(user, exporter, '對話匯出', '檢查更新');
    expect(await screen.findByText('剛剛', { selector: 'time' })).toBeVisible();
    unmount();

    const never = connectionWithList(({ checkedAt: _, ...list }) => list);
    const second = renderWithProviders(<InstalledPlugins />, { connection: never });
    expect(await screen.findByRole('switch', { name: '自動更新' })).toBeVisible();
    expect(screen.queryByText(/上次檢查/)).toBeNull();
    second.unmount();
  });

  it('shows why Claude Manager stopped a plugin, and leaves it no way to start', async () => {
    startWith('all');
    const { unmount } = renderWithProviders(<InstalledPlugins />);
    const clipboard = await pluginRow('剪貼簿同步');
    expect(within(clipboard).getByText('Claude Manager 已停用這個插件')).toBeVisible();
    expect(within(clipboard).getByText(/傳到說明以外的網域/)).toBeVisible();
    expect(within(clipboard).queryByRole('button', { name: '啟用' })).toBeNull();
    unmount();
  });

  it('opens the log of a plugin that stopped with an error', async () => {
    startWith('all');
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const timer = await pluginRow('專注計時');
    expect(within(timer).getByText('插件出錯停止了，原因寫在記錄裡。')).toBeVisible();
    await user.click(within(timer).getByRole('button', { name: '查看記錄' }));
    const sheet = await screen.findByRole('dialog', { name: '「專注計時」的記錄' });
    expect(await within(sheet).findByRole('log', { name: '記錄' })).toHaveTextContent('ERROR');
    unmount();
  });

  it('turns a plugin off and back on', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const proxy = await pluginRow('代理健康檢查');
    await chooseFromMenu(user, proxy, '代理健康檢查', '停用');
    expect(await within(proxy).findByText(/已停用/)).toBeVisible();
    await user.click(within(proxy).getByRole('button', { name: '啟用' }));
    await waitFor(() => expect(within(proxy).queryByText(/已停用/)).toBeNull());
    unmount();
  });

  it('uninstalls after asking, and puts it back from the toast', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const proxy = await pluginRow('代理健康檢查');
    await chooseFromMenu(user, proxy, '代理健康檢查', '解除安裝…');
    const dialog = await screen.findByRole('alertdialog', { name: '解除安裝「代理健康檢查」？' });
    expect(within(dialog).getByText(/資料保留 7 天/)).toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: '解除安裝' }));

    expect(await screen.findByText('已解除安裝「代理健康檢查」')).toBeVisible();
    await waitFor(() =>
      expect(screen.queryByText('代理健康檢查', { selector: 'span[title]' })).toBeNull(),
    );
    expect(screen.getByRole('heading', { name: '最近移除' })).toBeVisible();

    await user.click(screen.getByRole('button', { name: '還原' }));
    expect(await pluginRow('代理健康檢查')).toBeVisible();
    unmount();
  });

  it('restores a plugin removed in the last seven days', async () => {
    startWith('all');
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    expect(await screen.findByRole('heading', { name: '最近移除' })).toBeVisible();
    expect(screen.getByText(/前可以還原/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: '還原「番茄鐘」' }));
    expect(await screen.findByText('已還原「番茄鐘」')).toBeVisible();
    expect(await pluginRow('番茄鐘')).toBeVisible();
    unmount();
  });

  it('chooses the accounts an account plugin runs on, keeping at least one', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const radar = await pluginRow('額度雷達');
    await chooseFromMenu(user, radar, '額度雷達', '管理帳號…');
    const sheet = await screen.findByRole('dialog', { name: '「額度雷達」用在哪些帳號' });
    const save = within(sheet).getByRole('button', { name: '儲存' });
    expect(save).toBeDisabled();

    await user.click(within(sheet).getByRole('checkbox', { name: /Work/ }));
    await user.click(within(sheet).getByRole('checkbox', { name: /Research/ }));
    expect(within(sheet).getByText('至少選一個帳號')).toBeVisible();
    expect(save).toBeDisabled();

    await user.click(within(sheet).getByRole('checkbox', { name: /Personal/ }));
    await user.click(save);
    await waitFor(() => expect(within(radar).getByText('1 個帳號')).toBeVisible());
    expect(within(radar).getByText(/Personal/)).toBeVisible();
    unmount();
  });

  it('turns automatic updates off, after which updates wait for the person', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    const exporter = await pluginRow('對話匯出');
    await user.click(screen.getByRole('switch', { name: '自動更新' }));
    expect(await within(exporter).findByText('有新版本 2.3.0')).toBeVisible();
    expect(within(exporter).getByRole('button', { name: '更新' })).toBeVisible();
    unmount();
  });

  it('finds plugins by name or developer, and says when nothing matches', async () => {
    const first = renderWithProviders(<InstalledPlugins query="阿哲" />);
    expect(await pluginRow('對話匯出')).toBeVisible();
    expect(screen.queryByText('額度雷達', { selector: 'span[title]' })).toBeNull();
    expect(screen.queryByRole('heading', { name: '帳號級' })).toBeNull();
    first.unmount();

    const second = renderWithProviders(<InstalledPlugins query="nothing-here" />);
    expect(await screen.findByText('沒有符合「nothing-here」的插件')).toBeVisible();
    second.unmount();
  });

  it('leads to the store when nothing is installed', async () => {
    startWith('empty');
    const browse = vi.fn();
    const { user, unmount } = renderWithProviders(<InstalledPlugins onBrowse={browse} />);
    expect(await screen.findByText('還沒有安裝插件')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '探索插件' }));
    expect(browse).toHaveBeenCalled();
    unmount();
  });

  it('opens a plugin and its store page from the row', async () => {
    const open = vi.fn();
    const show = vi.fn();
    const { user, unmount } = renderWithProviders(
      <InstalledPlugins onOpenPlugin={open} onShowPlugin={show} />,
    );
    const exporter = await pluginRow('對話匯出');
    await user.click(within(exporter).getByRole('button', { name: '開啟' }));
    expect(open).toHaveBeenCalledWith(expect.objectContaining({ slug: 'chat-export' }));
    await user.click(within(exporter).getByRole('button', { name: '在商店查看「對話匯出」' }));
    expect(show).toHaveBeenCalledWith('chat-export');
    unmount();
  });

  it('shows plugin icons only as pictures, and asks for each one once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked: string[] = [];
    const call = connection.client.call.bind(connection.client);
    connection.client.call = (async (method: string, params: unknown) => {
      if (method === 'plugin.icon') asked.push((params as { plugin: string }).plugin);
      return call(method as never, params as never);
    }) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });

    const proxy = await pluginRow('代理健康檢查');
    await waitFor(() => expect(proxy.querySelector('img')).not.toBeNull());
    const picture = proxy.querySelector('img') as HTMLImageElement;
    expect(picture.getAttribute('src')).toMatch(/^data:image\/svg\+xml/);
    // No plugin's SVG is ever put into the page as markup: every drawing there is the app's own.
    for (const drawing of document.querySelectorAll('svg')) {
      expect(drawing).toHaveClass('lucide');
    }

    await chooseFromMenu(user, proxy, '代理健康檢查', '停用');
    await within(proxy).findByText(/已停用/);
    await user.click(within(proxy).getByRole('button', { name: '啟用' }));
    await waitFor(() => expect(within(proxy).queryByText(/已停用/)).toBeNull());
    expect(asked.length).toBeGreaterThanOrEqual(5);
    expect(new Set(asked).size).toBe(asked.length);
    unmount();
  });

  it('shows a plugin Claude Manager stopped, and why, on a computer signed out of the membership', async () => {
    startWith('all');
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('auth.logout', null);
    const { unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const clipboard = await pluginRow('剪貼簿同步');
    expect(within(clipboard).getByText('Claude Manager 已停用這個插件')).toBeVisible();
    expect(within(clipboard).getByText(/傳到說明以外的網域/)).toBeVisible();
    unmount();
  });

  it('keeps a name piled with combining marks to its own line', async () => {
    const zalgo = `Z${'\u0336\u0315\u0361\u0322'.repeat(12)}algo`;
    const connection = connectionWithList((list) => ({
      ...list,
      plugins: list.plugins.map((plugin) =>
        plugin.slug === 'proxy-health' ? { ...plugin, name: zalgo, publisher: zalgo } : plugin,
      ),
    }));
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });

    const row = await pluginRow(zalgo);
    expect(within(row).getByText(zalgo, { selector: 'span[title]' })).toHaveClass('name');
    expect(clips(rowCss, '.name')).toBe(true);
    expect(within(row).getByText(zalgo, { selector: 'span:not([title])' })).toHaveClass(
      'publisher',
    );
    expect(clips(rowCss, '.publisher')).toBe(true);

    await chooseFromMenu(user, row, zalgo, '解除安裝…');
    const dialog = await screen.findByRole('alertdialog', { name: `解除安裝「${zalgo}」？` });
    await user.click(within(dialog).getByRole('button', { name: '解除安裝' }));
    const toast = await screen.findByText(/^已解除安裝「Z/);
    expect(toast.textContent).not.toMatch(/\p{M}{5}/u);
    unmount();
  });
});

describe('InstalledPlugins in developer mode', () => {
  it('lists the plugins loaded from folders in a section of their own', async () => {
    window.history.replaceState(null, '', '/?dev=running');
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked: string[] = [];
    const call = connection.client.call.bind(connection.client);
    connection.client.call = (async (method: string, params: unknown) => {
      if (method === 'plugin.icon') asked.push((params as { plugin: string }).plugin);
      return call(method as never, params as never);
    }) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });

    const section = await screen.findByRole('region', { name: '開發中' });
    expect(within(section).getByText('從這台電腦的資料夾載入，只在這台電腦執行。')).toBeVisible();
    const [row, ...others] = within(section).getAllByRole('listitem');
    expect(others).toHaveLength(0);
    if (!row) throw new Error('no row in 開發中');
    expect(within(row).getByText('額度雷達', { selector: 'span[title]' })).toBeVisible();
    expect(within(row).getByText('quota-radar')).toBeVisible();
    expect(within(row).getByRole('img', { name: '開發中' })).toBeInTheDocument();
    // Not in the store: no page there, no update check, and the default icon.
    expect(within(row).queryByRole('button', { name: '在商店查看「額度雷達」' })).toBeNull();
    const dev = (await connection.client.call('plugin.list', null)).plugins.find(
      (plugin) => plugin.dev !== undefined,
    );
    expect(dev?.slug).toBe('dev--quota-radar');
    expect(asked).not.toContain(dev?.id);

    // The store's own 額度雷達 stays in its section, apart from the one in development.
    const store = screen.getByRole('region', { name: '帳號級' });
    expect(within(store).getByText('額度雷達', { selector: 'span[title]' })).toBeVisible();
    expect(within(store).queryByText('quota-radar')).toBeNull();

    // In developer mode the log follows the plugin live, and what it did shows too.
    await user.click(within(row).getByRole('button', { name: '「額度雷達」的動作' }));
    expect(await screen.findByRole('menuitem', { name: '用量' })).toBeVisible();
    expect(screen.queryByRole('menuitem', { name: '檢查更新' })).toBeNull();
    expect(screen.getByRole('menuitem', { name: '移除…' })).toBeVisible();
    unmount();
  });

  it('lets the folders of a plugin in development that opens conversations be picked', async () => {
    window.history.replaceState(null, '', '/?dev=running');
    const sends = { scope: 'chat.send', host: null, text: 'Opens conversations', why: null };
    const connection = connectionWithList((list) => ({
      ...list,
      plugins: list.plugins.map((plugin) =>
        plugin.dev === undefined
          ? plugin
          : { ...plugin, abilities: { ...plugin.abilities, does: [sends] } },
      ),
    }));
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const section = await screen.findByRole('region', { name: '開發中' });
    const [row] = within(section).getAllByRole('listitem');
    if (!row) throw new Error('no row in 開發中');
    await chooseFromMenu(user, row, '額度雷達', '管理資料夾…');
    expect(await screen.findByRole('dialog')).toBeVisible();
    unmount();
  });

  it('leaves out the store’s note about restoring when only plugins in development are listed', async () => {
    window.history.replaceState(null, '', '/?dev=disabled&plugins=empty');
    const { unmount } = renderWithProviders(<InstalledPlugins />);
    const section = await screen.findByRole('region', { name: '開發中' });
    expect(within(section).getByText('天氣卡片', { selector: 'span[title]' })).toBeVisible();
    expect(screen.queryByText(/資料保留 7 天/)).toBeNull();
    unmount();
  });
});
