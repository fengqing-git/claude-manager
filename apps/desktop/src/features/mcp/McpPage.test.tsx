import { focusManager } from '@tanstack/react-query';
import { act, screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { initialMcpServers } from '@/ipc/mock/mcp';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { McpPage } from './McpPage';

type Call = { method: string; params: unknown };

/** Records every call, and lets a test answer some methods itself. */
function intercept(
  connection: MockConnection,
  answer: (method: string, params: unknown) => unknown = () => undefined,
): Call[] {
  const calls: Call[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    calls.push({ method, params });
    const answered = await answer(method, params);
    return answered === undefined ? call(method as never, params as never) : answered;
  }) as typeof connection.client.call;
  return calls;
}

function quietConnection() {
  return createMockConnection({ live: false, latency: 0 });
}

/** The row whose name is `name`; rows open a server's sheet when clicked. */
async function serverRow(name: string) {
  const [row] = await serverRows(name);
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

async function serverRows(name: string) {
  const targets = await screen.findAllByRole('button', { name }, { timeout: 3000 });
  return targets.map((target) => {
    const row = target.closest('li');
    if (!row) throw new Error(`no row for ${name}`);
    return row;
  });
}

function rowNames() {
  return within(screen.getByRole('list', { name: 'MCP 伺服器' }))
    .getAllByRole('listitem')
    .map((row) => row.querySelector('p button')?.textContent);
}

/** A server row in one account's own group. */
async function accountRow(account: string, name: string) {
  const list = await screen.findByRole('list', { name: `${account} 的伺服器` }, { timeout: 3000 });
  const row = within(list).getByRole('button', { name }).closest('li');
  if (!row) throw new Error(`no row for ${name} in ${account}`);
  return row;
}

/** Opens a server's sheet from its row, as people do. */
async function openServer(user: UserEvent, row: HTMLElement, name: string) {
  const target = within(row)
    .getAllByRole('button')
    .find((button) => button.textContent === name);
  if (!target) throw new Error(`no target for ${name}`);
  await user.click(target);
  return screen.findByRole('dialog', { name });
}

/** Picks an item from a row's ⋯ menu. */
async function rowMenu(user: UserEvent, row: HTMLElement, name: string, item: string) {
  await user.click(within(row).getByRole('button', { name: `「${name}」的動作` }));
  return screen.findByRole('menuitem', { name: item });
}

describe('McpPage', () => {
  it('lists every server with how accounts reach it and where it comes from, problems first', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<McpPage />);
    await serverRow('chrome-devtools');
    expect(rowNames()).toEqual([
      'postgres',
      'chrome-devtools',
      'figma',
      'Claude Manager 回報',
      'Claude Manager 分享連結',
      'unity',
      'home-assistant',
      'issue-tracker',
    ]);

    const chrome = await serverRow('chrome-devtools');
    expect(within(chrome).getByText('Claude Code 全域設定')).toBeVisible();
    expect(within(chrome).getByText('在 Mac 上執行')).toBeVisible();
    expect(
      within(chrome).getByText('可以使用：Work、Personal、Client A、Research'),
    ).toBeInTheDocument();

    const unity = await serverRow('unity');
    expect(
      within(unity).getByText(/Claude Code 專案「space-rally」 · ~\/Developer\/space-rally/),
    ).toBeVisible();
    expect(within(unity).getByText('可以使用：Work、Client A')).toBeInTheDocument();

    expect(within(await serverRow('figma')).getByText('經 Mac 轉接')).toBeVisible();
    const tracker = await serverRow('issue-tracker');
    expect(within(tracker).getByText('在 Claude Manager 新增')).toBeVisible();
    expect(within(tracker).getByText('帳號自行連線')).toBeVisible();

    // Claude's own reporting is built in and on for every account until turned off.
    const feedback = await serverRow('Claude Manager 回報');
    expect(within(feedback).getByText('Claude Manager 內建')).toBeVisible();
    expect(within(feedback).getByText('直接送給 Claude Manager 團隊')).toBeVisible();
    expect(
      within(feedback).getByText('可以使用：Work、Personal、Client A、Research'),
    ).toBeInTheDocument();

    // So is publishing share pages, named as the settings section that manages them.
    const pages = await serverRow('Claude Manager 分享連結');
    expect(within(pages).getByText('Claude Manager 內建')).toBeVisible();
    expect(within(pages).getByText('發布到 Claude Manager 伺服器')).toBeVisible();

    // Nothing explains sharing above the list any more; the sheets say it where it matters.
    expect(screen.queryByRole('complementary')).toBeNull();
    unmount();
  });

  it('puts each account’s own servers under that account, its state said once', async () => {
    const { unmount } = renderWithProviders(<McpPage />);
    const work = await screen.findByRole('list', { name: 'Work 的伺服器' }, { timeout: 3000 });
    expect(
      within(work)
        .getAllByRole('listitem')
        .map((row) => row.querySelector('p button')?.textContent),
    ).toEqual(['context7', 'discord', 'fakechat', 'imessage', 'telegram', 'vm-tools']);
    const context7 = await accountRow('Work', 'context7');
    expect(
      within(context7).getByText('專案共用設定 · 外掛 · claude-plugins-official'),
    ).toBeVisible();
    expect(context7).not.toHaveTextContent('/home/');
    expect(within(context7).getByRole('switch', { name: 'Work 使用 context7' })).toBeChecked();
    expect(within(await accountRow('Work', 'imessage')).getByRole('switch')).not.toBeChecked();
    // Research is stopped: said once, above its servers, and its switches wait.
    const research = screen.getByRole('list', { name: 'Research 的伺服器' });
    const header = screen.getByRole('heading', { level: 3, name: 'Research' }).parentElement;
    expect(header).toHaveTextContent('已停止，啟動後才能變更');
    expect(research).not.toHaveTextContent('啟動後才能變更');
    expect(
      within(await accountRow('Research', 'discord')).getByRole('switch', {
        name: 'Research 使用 discord',
      }),
    ).toBeDisabled();
    expect(screen.getByRole('heading', { level: 3, name: 'Client A' })).toBeVisible();
    unmount();
  });

  it('turns an account’s own server off right from its row', async () => {
    const connection = quietConnection();
    const calls = intercept(connection);
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const row = await accountRow('Personal', 'telegram');
    await user.click(within(row).getByRole('switch', { name: 'Personal 使用 telegram' }));
    expect(calls).toContainEqual({
      method: 'mcp.setEnabled',
      params: {
        server: `vm:${ids.personal}:project:telegram`,
        instance: ids.personal,
        enabled: false,
      },
    });
    unmount();
  });

  it('shows what a server runs, its secrets by name, and what turning it on means', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<McpPage />);
    const chrome = await openServer(user, await serverRow('chrome-devtools'), 'chrome-devtools');
    expect(within(chrome).getByText('npx -y chrome-devtools-mcp@latest')).toBeVisible();
    expect(within(chrome).getByText('開啟的帳號能以你的權限在 Mac 上執行它')).toBeVisible();
    await user.click(within(chrome).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const unity = await openServer(user, await serverRow('unity'), 'unity');
    expect(within(unity).getByText('UNITY_PORT')).toBeVisible();
    expect(within(unity).getByText('只提供給在這個資料夾裡工作的工作階段')).toBeVisible();
    await user.click(within(unity).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const figma = await openServer(user, await serverRow('figma'), 'figma');
    expect(within(figma).getByText('http://127.0.0.1:3845/mcp')).toBeVisible();
    expect(within(figma).getByText('開啟的帳號能透過它操作 Mac 上的軟體')).toBeVisible();
    await user.click(within(figma).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const tracker = await openServer(user, await serverRow('issue-tracker'), 'issue-tracker');
    expect(within(tracker).getByText('Authorization')).toBeVisible();
    expect(within(tracker).getByText('標頭的值會交給開啟它的帳號')).toBeVisible();
    expect(within(tracker).getByText('它的設定與金鑰會交給開啟的帳號')).toBeVisible();
    unmount();
  });

  it('explains a server that can’t be offered, with the daemon’s reason under details', async () => {
    const { user, unmount } = renderWithProviders(<McpPage />);
    const postgres = await serverRow('postgres');
    expect(within(postgres).getByText('無法使用')).toBeVisible();
    expect(within(postgres).getByText('帳號目前用不到這個伺服器')).toBeVisible();
    expect(
      within(postgres).getByText('在 Claude Code 裡修正它的設定後，這裡會自動更新。'),
    ).toBeVisible();
    expect(within(postgres).getByRole('button', { name: '重新檢查' })).toBeVisible();

    const sheet = await openServer(user, postgres, 'postgres');
    await user.click(within(sheet).getByRole('button', { name: '詳細資訊' }));
    expect(
      await within(sheet).findByText('the command "uvx" was not found on this computer'),
    ).toBeVisible();
    unmount();
  });

  it('turns a server off for one account at once', async () => {
    const connection = quietConnection();
    const calls = intercept(connection);
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const chrome = await openServer(user, await serverRow('chrome-devtools'), 'chrome-devtools');
    const research = within(chrome).getByRole('switch', { name: 'Research 可以使用' });
    expect(research).toBeChecked();

    await user.click(research);
    expect(research).not.toBeChecked();
    expect(calls).toContainEqual({
      method: 'mcp.setEnabled',
      params: { server: 'claudeUser:chrome-devtools', instance: ids.research, enabled: false },
    });
    await waitFor(async () => {
      const { servers } = await connection.client.call('mcp.list', null);
      const server = servers.find((entry) => entry.name === 'chrome-devtools');
      expect(server?.disabledFor).toEqual([ids.research]);
    });
    await user.click(within(chrome).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(
      within(await serverRow('chrome-devtools')).getByText('可以使用：Work、Personal、Client A'),
    ).toBeInTheDocument();

    // Turning it back on for the account that had it off.
    const unity = await openServer(user, await serverRow('unity'), 'unity');
    await user.click(within(unity).getByRole('switch', { name: 'Personal 可以使用' }));
    await waitFor(async () => {
      const { servers } = await connection.client.call('mcp.list', null);
      expect(servers.find((entry) => entry.name === 'unity')?.disabledFor).toEqual([ids.research]);
    });
    unmount();
  });

  it('puts the switch back and says why when the daemon refuses', async () => {
    const connection = quietConnection();
    // Held open, so the switch can be seen in its new place before the refusal arrives.
    const pending: { refuse?: () => void } = {};
    intercept(connection, (method) =>
      method === 'mcp.setEnabled'
        ? new Promise((_, reject) => {
            pending.refuse = () => reject(new DaemonError(apiError('internal', 'could not save')));
          })
        : undefined,
    );
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const chrome = await openServer(user, await serverRow('chrome-devtools'), 'chrome-devtools');
    const work = within(chrome).getByRole('switch', { name: 'Work 可以使用' });

    await user.click(work);
    expect(work).not.toBeChecked();
    await waitFor(() => expect(pending.refuse).toBeDefined());
    pending.refuse?.();
    await waitFor(() => expect(work).toBeChecked());
    expect(await screen.findByText('發生了未預期的問題')).toBeInTheDocument();
    unmount();
  });

  it('removes a server added in Claude Manager after asking, and only those', async () => {
    const connection = quietConnection();
    const calls = intercept(connection);
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const chrome = await serverRow('chrome-devtools');
    await user.click(within(chrome).getByRole('button', { name: '「chrome-devtools」的動作' }));
    await screen.findByRole('menuitem', { name: '編輯…' });
    expect(screen.queryByRole('menuitem', { name: '移除…' })).toBeNull();
    await user.keyboard('{Escape}');

    const tracker = await serverRow('issue-tracker');
    await user.click(await rowMenu(user, tracker, 'issue-tracker', '移除…'));
    const dialog = await screen.findByRole('alertdialog', { name: '移除「issue-tracker」？' });
    expect(dialog).toHaveTextContent('包括金鑰');
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();

    await user.click(within(dialog).getByRole('button', { name: '移除' }));
    expect(calls).toContainEqual({
      method: 'mcp.remove',
      params: { server: 'manual:issue-tracker' },
    });
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: 'issue-tracker' })).not.toBeInTheDocument(),
    );
    expect(await screen.findByText('已移除「issue-tracker」。')).toBeInTheDocument();
    const { servers } = await connection.client.call('mcp.list', null);
    expect(servers.map((server) => server.name)).not.toContain('issue-tracker');
    unmount();
  });

  it('removes from the server’s sheet too, closing the sheet for the question', async () => {
    const connection = quietConnection();
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const sheet = await openServer(user, await serverRow('home-assistant'), 'home-assistant');
    await user.click(within(sheet).getByRole('button', { name: '移除…' }));
    expect(
      await screen.findByRole('alertdialog', { name: '移除「home-assistant」？' }),
    ).toBeVisible();
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'home-assistant' })).not.toBeInTheDocument(),
    );
    unmount();
  });

  it('says where servers come from when there are none yet', async () => {
    pretendPlatform('mac');
    const connection = quietConnection();
    intercept(connection, (method) => (method === 'mcp.list' ? { servers: [] } : undefined));
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    expect(await screen.findByRole('heading', { name: '還沒有 MCP 伺服器' })).toBeVisible();
    expect(screen.getByText(/Mac 上與各帳號沙箱裡的 Claude Code 設定的伺服器/)).toBeVisible();

    await user.click(screen.getByRole('button', { name: '新增伺服器' }));
    expect(await screen.findByRole('dialog', { name: '新增 MCP 伺服器' })).toBeVisible();
    unmount();
  });

  it('says what went wrong when the servers can’t be read, with a way to try again', async () => {
    const connection = quietConnection();
    let refuse = true;
    intercept(connection, (method) => {
      if (method !== 'mcp.list' || !refuse) return undefined;
      throw new DaemonError(apiError('internal', 'could not read'));
    });
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    expect(await screen.findByText('無法讀取 MCP 伺服器', {}, { timeout: 3000 })).toBeVisible();
    refuse = false;
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await serverRow('chrome-devtools')).toBeInTheDocument();
    unmount();
  });

  it('speaks of this PC on Windows', async () => {
    pretendPlatform('windows');
    const { user, unmount } = renderWithProviders(<McpPage />);
    const chrome = await serverRow('chrome-devtools');
    expect(within(chrome).getByText('在這台電腦上執行')).toBeVisible();
    expect(within(await serverRow('figma')).getByText('經這台電腦轉接')).toBeVisible();
    const sheet = await openServer(user, chrome, 'chrome-devtools');
    expect(within(sheet).getByText('開啟的帳號能以你的權限在這台電腦上執行它')).toBeVisible();
    expect(document.body.textContent).not.toMatch(/\bMac\b/);
    unmount();
  });

  it('reads in English', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<McpPage />, { language: 'en' });
    const tracker = await serverRow('issue-tracker');
    expect(within(tracker).getByText('Added in Claude Manager')).toBeVisible();
    expect(within(tracker).getByText('Account connects directly')).toBeVisible();
    const sheet = await openServer(user, tracker, 'issue-tracker');
    expect(within(sheet).getByRole('switch', { name: 'Research can use it' })).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/\bVM\b/);
    unmount();
  });

  it('shows same-named VM servers separately, with only the source account switch', async () => {
    const connection = quietConnection();
    const calls = intercept(connection);
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const rows = await serverRows('vm-tools');
    expect(rows).toHaveLength(2);
    const work = await accountRow('Work', 'vm-tools');
    const research = await accountRow('Research', 'vm-tools');
    expect(within(work).getByText('全域設定')).toBeVisible();
    expect(within(work).queryByText('在來源帳號的沙箱裡執行')).toBeNull();
    expect(within(research).getByRole('switch')).toBeDisabled();

    const workSheet = await openServer(user, work, 'vm-tools');
    expect(within(workSheet).getAllByRole('switch')).toHaveLength(1);
    expect(within(workSheet).queryByRole('switch', { name: 'Personal 可以使用' })).toBeNull();
    expect(workSheet).not.toHaveTextContent('<stored in VM>');
    expect(workSheet).toHaveTextContent('Claude Code 下次讀取設定時生效');
    expect(workSheet).toHaveTextContent('引數、連線設定與金鑰留在來源帳號的沙箱裡');
    // The interface says 「Linux 環境」, never VM.
    expect(document.body.textContent).not.toMatch(/\bVM\b/);
    await user.click(within(workSheet).getByRole('switch', { name: 'Work 可以使用' }));
    expect(calls).toContainEqual({
      method: 'mcp.setEnabled',
      params: { server: `vm:${ids.work}:user:vm-tools`, instance: ids.work, enabled: false },
    });
    await user.click(within(workSheet).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const researchSheet = await openServer(user, research, 'vm-tools');
    expect(within(researchSheet).getByRole('switch', { name: 'Research 可以使用' })).toBeDisabled();
    expect(within(researchSheet).getByRole('button', { name: '移除…' })).toBeDisabled();
    expect(researchSheet).toHaveTextContent('來源帳號已停止，啟動後才能變更');
    expect(calls.some((call) => call.method === 'instance.start')).toBe(false);
    unmount();
  });

  it('removes only the selected VM source after explaining the scope', async () => {
    const connection = quietConnection();
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const work = await accountRow('Work', 'vm-tools');
    await user.click(await rowMenu(user, work, 'vm-tools', '移除…'));
    const dialog = await screen.findByRole('alertdialog', { name: '移除「vm-tools」？' });
    expect(dialog).toHaveTextContent('帳號「Work」的 Claude Code 全域設定');
    expect(dialog).toHaveTextContent('只會移除來源帳號沙箱裡的這筆 MCP 設定');
    expect(dialog).toHaveTextContent('不影響其他帳號或已安裝的套件');
    await user.click(within(dialog).getByRole('button', { name: '移除' }));
    await waitFor(() =>
      expect(screen.getAllByRole('button', { name: 'vm-tools' })).toHaveLength(1),
    );
    expect(await accountRow('Research', 'vm-tools')).toBeInTheDocument();
    expect(
      within(await screen.findByRole('list', { name: 'Work 的伺服器' })).queryByRole('button', {
        name: 'vm-tools',
      }),
    ).toBeNull();
    unmount();
  });

  it('disables confirmation if the source account stops while the removal dialog is open', async () => {
    const connection = quietConnection();
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const work = await accountRow('Work', 'vm-tools');
    await user.click(await rowMenu(user, work, 'vm-tools', '移除…'));
    const dialog = await screen.findByRole('alertdialog', { name: '移除「vm-tools」？' });
    await act(async () =>
      connection.client.call('instance.stop', { instance: ids.work, force: true }),
    );
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: '移除' })).toBeDisabled(),
    );
    expect(dialog).toHaveTextContent('來源帳號已停止，啟動後才能變更');
    const { servers } = await connection.client.call('mcp.list', null);
    expect(servers.find((server) => server.id === `vm:${ids.work}:user:vm-tools`)).toBeDefined();
    unmount();
  });

  it('explains that removing a shared project MCP only hides and disables it for its source account', async () => {
    const connection = quietConnection();
    const servers = initialMcpServers().map((server) =>
      server.id === `vm:${ids.work}:user:vm-tools`
        ? {
            ...server,
            source: { vm: { instance: ids.work, scope: 'project' as const, path: '/work/shared' } },
          }
        : server,
    );
    intercept(connection, (method) => (method === 'mcp.list' ? { servers } : undefined));
    const { user, unmount } = renderWithProviders(<McpPage />, { connection });
    const project = await accountRow('Work', 'vm-tools');
    expect(within(project).getByText('專案共用設定 · /work/shared')).toBeVisible();
    await user.click(await rowMenu(user, project, 'vm-tools', '移除…'));
    const dialog = await screen.findByRole('alertdialog', { name: '移除「vm-tools」？' });
    expect(dialog).toHaveTextContent('帳號「Work」的專案共用設定 · /work/shared');
    expect(dialog).toHaveTextContent('從來源帳號的管理清單移除，並在該帳號停用');
    expect(dialog).toHaveTextContent('專案的共用設定檔會保留，其他帳號仍可使用');
    expect(dialog).not.toHaveTextContent('這筆 MCP 設定與其儲存的金鑰');
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    unmount();
  });

  it('refreshes terminal changes while visible and pauses polling in the background', async () => {
    const connection = quietConnection();
    let servers = initialMcpServers();
    const calls = intercept(connection, (method) =>
      method === 'mcp.list' ? { servers } : undefined,
    );
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    const { unmount } = renderWithProviders(<McpPage />, { connection });
    try {
      await serverRow('chrome-devtools');
      focusManager.setFocused(true);
      servers = servers.filter((server) => server.name !== 'vm-tools');
      await act(async () => vi.advanceTimersByTimeAsync(5_000));
      await waitFor(() =>
        expect(screen.queryAllByRole('button', { name: 'vm-tools' })).toHaveLength(0),
      );
      focusManager.setFocused(false);
      const before = calls.filter((call) => call.method === 'mcp.list').length;
      await act(async () => vi.advanceTimersByTimeAsync(10_000));
      expect(calls.filter((call) => call.method === 'mcp.list')).toHaveLength(before);
    } finally {
      unmount();
      focusManager.setFocused(undefined);
      vi.useRealTimers();
    }
  });
});
