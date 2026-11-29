import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SshServersPage } from './SshServersPage';
import { useSshTerminalStore } from './terminal/sshTerminalStore';
import { useSshTestStore } from './useSshTests';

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
    const own = answer(method, params);
    if (own !== undefined) return own;
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return calls;
}

async function serverRow(name: string) {
  const target = await screen.findByRole('button', { name: new RegExp(`^${name}，`) });
  const row = target.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

afterEach(() => {
  useSshTestStore.setState({ results: {}, testing: {}, accepted: {} });
  useSshTerminalStore.getState().closeAll();
});

describe('SshServersPage', () => {
  it('lists each server: where it is, how it connects, what it is for, who may use it', async () => {
    const { unmount } = renderWithProviders(<SshServersPage />);
    expect(await screen.findByText('7 台')).toBeVisible();

    const web = await serverRow('prod-web');
    expect(within(web).getByText('deploy@10.0.1.12:22')).toBeVisible();
    expect(within(web).getByText('經 bastion')).toBeVisible();
    expect(within(web).getByText(/正式環境網站/)).toBeVisible();
    expect(within(web).getByRole('link', { name: 'Work' })).toHaveAttribute(
      'href',
      expect.stringContaining('/accounts/1'),
    );
    expect(await within(web).findByText('2 個背景工作')).toBeVisible();
    expect(within(web).getByText('1 個傳輸')).toBeVisible();

    const gpu = await serverRow('tokyo-gpu');
    expect(within(gpu).getByText('經 Tokyo 1')).toBeVisible();
    expect(within(gpu).getByText('主機金鑰未確認')).toBeVisible();
    expect(screen.getByRole('button', { name: 'tokyo-gpu，主機金鑰未確認' })).toBeVisible();

    expect(
      within(await serverRow('staging')).getByText('ubuntu@staging.example.com:2222'),
    ).toBeVisible();
    expect(
      within(await serverRow('ci-runner')).getByRole('list', { name: /Work、Personal/ }),
    ).toBeVisible();
    unmount();
  });

  it('closes a port Claude forwarded, from the line under its server', async () => {
    const { user, unmount } = renderWithProviders(<SshServersPage />);
    const db = await serverRow('prod-db');
    expect(await within(db).findByText('轉發 5432 → 127.0.0.1:5432（Work）')).toBeVisible();
    await user.click(within(db).getByRole('button', { name: '關閉轉發 5432' }));
    expect(await screen.findByText('已關閉轉發 5432。')).toBeVisible();
    await waitFor(() => expect(within(db).queryByText(/轉發 5432/)).not.toBeInTheDocument());
    unmount();
  });

  it('finds servers by name, address or note, and says when nothing matches', async () => {
    const { user, unmount } = renderWithProviders(<SshServersPage />);
    await serverRow('bastion');
    const search = screen.getByRole('textbox', { name: '搜尋伺服器' });
    await user.type(search, 'postgres');
    await waitFor(() => expect(screen.queryByRole('button', { name: /^bastion，/ })).toBeNull());
    expect(await serverRow('prod-db')).toBeVisible();
    await user.clear(search);
    await user.type(search, 'nothing-here');
    expect(await screen.findByText('沒有符合「nothing-here」的伺服器')).toBeVisible();
    await user.keyboard('{Escape}');
    expect(await serverRow('bastion')).toBeVisible();
    unmount();
  });

  it('copies the ssh command, leaving out the usual port', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const copy = vi.spyOn(connection.host, 'copyText');
    const { user, unmount } = renderWithProviders(<SshServersPage />, { connection });
    await user.click(
      within(await serverRow('staging')).getByRole('button', { name: '「staging」的動作' }),
    );
    await user.click(await screen.findByRole('menuitem', { name: '複製 ssh 指令' }));
    await waitFor(() =>
      expect(copy).toHaveBeenCalledWith('ssh -p 2222 ubuntu@staging.example.com'),
    );

    await user.pointer({ keys: '[MouseRight]', target: await serverRow('bastion') });
    await user.click(await screen.findByRole('menuitem', { name: '複製 ssh 指令' }));
    await waitFor(() => expect(copy).toHaveBeenCalledWith('ssh ops@bastion.example.net'));
    unmount();
  });

  it('asks about an unknown host key under the row, and keeps it once trusted', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const calls = intercept(connection);
    const { user, unmount } = renderWithProviders(<SshServersPage />, { connection });
    const gpu = await serverRow('tokyo-gpu');
    await user.click(within(gpu).getByRole('button', { name: '測試「tokyo-gpu」' }));
    const card = await within(gpu).findByRole('region', { name: '第一次連到這台伺服器' });
    expect(within(card).getByText(/^SHA256:/)).toBeVisible();
    expect(within(card).getByText('ED25519')).toBeVisible();

    await user.click(within(card).getByRole('button', { name: '信任並繼續' }));
    expect(await within(gpu).findByText(/^已連線 · Linux/)).toBeVisible();
    const tests = calls.filter((entry) => entry.method === 'sshServer.test');
    expect(tests[0]?.params).toMatchObject({ server: expect.any(String), acceptHostKey: null });
    expect(tests[1]?.params).toMatchObject({
      acceptHostKey: expect.stringMatching(/^ssh-ed25519 /),
    });
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'tokyo-gpu，閒置' })).toBeVisible(),
    );
    unmount();
  });

  it('warns in red about a changed host key and asks twice before trusting it', async () => {
    const { user, unmount } = renderWithProviders(<SshServersPage />);
    const nas = await serverRow('home-nas');
    await user.click(within(nas).getByRole('button', { name: '測試「home-nas」' }));
    const card = await within(nas).findByRole('region', { name: '這台伺服器的主機金鑰變了' });
    expect(within(card).getByText('之前信任的')).toBeVisible();
    expect(within(card).getByText('現在的')).toBeVisible();
    expect(within(card).queryByRole('button', { name: '信任新的金鑰' })).toBeNull();
    await user.click(within(card).getByRole('button', { name: '仍要信任…' }));
    expect(within(card).getByRole('status')).toHaveTextContent('只有在確定伺服器重新安裝過');
    await user.click(within(card).getByRole('button', { name: '信任新的金鑰' }));
    expect(await within(nas).findByText(/^已連線 · /)).toBeVisible();
    unmount();
  });

  it('opens a terminal and goes to the SSH terminal page', async () => {
    const { user, router, unmount } = renderWithProviders(<SshServersPage />);
    await user.click(
      within(await serverRow('staging')).getByRole('button', { name: '開啟「staging」的終端機' }),
    );
    expect(useSshTerminalStore.getState().order).toHaveLength(1);
    await waitFor(() => expect(router.state.location.pathname).toBe('/ssh/terminal'));
    unmount();
  });

  it('shows an empty state with both ways to add servers', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    intercept(connection, (method) => (method === 'sshServer.list' ? [] : undefined));
    const { user, unmount } = renderWithProviders(<SshServersPage />, { connection });
    expect(await screen.findByRole('heading', { name: '還沒有 SSH 伺服器' })).toBeVisible();
    expect(screen.getByRole('button', { name: '從 SSH 設定匯入' })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '新增伺服器' }));
    expect(await screen.findByRole('dialog', { name: '新增 SSH 伺服器' })).toBeVisible();
    unmount();
  });

  it('says when the list could not be read, with a retry', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    let fail = true;
    intercept(connection, (method) => {
      if (method === 'sshServer.list' && fail) {
        throw new DaemonError({ code: 'disconnected', message: 'gone' });
      }
      return undefined;
    });
    const { user, unmount } = renderWithProviders(<SshServersPage />, { connection });
    expect(await screen.findByText('無法讀取 SSH 伺服器', {}, { timeout: 4000 })).toBeVisible();
    fail = false;
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await screen.findByText('7 台')).toBeVisible();
    unmount();
  });
});
