import { screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { McpPage } from './McpPage';

const SECRET = 'sk-live-0123456789';

function recordAdds(connection: MockConnection, refuse?: DaemonError): unknown[] {
  const adds: unknown[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (method === 'mcp.add') {
      adds.push(params);
      if (refuse) throw refuse;
    }
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return adds;
}

async function openSheet(refuse?: DaemonError) {
  pretendPlatform('mac');
  const connection = createMockConnection({ live: false, latency: 0 });
  const adds = recordAdds(connection, refuse);
  const view = renderWithProviders(<McpPage />, { connection });
  await screen.findByRole('button', { name: 'chrome-devtools' }, { timeout: 3000 });
  await view.user.click(screen.getByRole('button', { name: '新增伺服器' }));
  const sheet = await screen.findByRole('dialog', { name: '新增 MCP 伺服器' });
  return { ...view, adds, sheet };
}

async function serverRow(name: string) {
  const row = (await screen.findByRole('button', { name })).closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

/** Opens the added server's sheet once the add sheet has gone. */
async function openServer(user: UserEvent, name: string) {
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  await user.click(await screen.findByRole('button', { name }));
  return screen.findByRole('dialog', { name });
}

// Whole forms are typed key by key: over 5 s on a busy machine.
describe('AddMcpServerSheet', { timeout: 20_000 }, () => {
  it('allows a shared host server to have the same name as an account-local VM server', async () => {
    const { user, adds, sheet, unmount } = await openSheet();
    await user.type(within(sheet).getByLabelText('名稱'), 'vm-tools');
    await user.type(within(sheet).getByLabelText('指令'), 'npx');
    await user.click(within(sheet).getByRole('button', { name: '新增' }));
    await waitFor(() => expect(adds).toHaveLength(1));
    await waitFor(() =>
      expect(screen.getAllByRole('button', { name: 'vm-tools' })).toHaveLength(3),
    );
    unmount();
  });

  it('adds a command with arguments and secret environment variables', async () => {
    const { user, adds, sheet, connection, unmount } = await openSheet();
    expect(within(sheet).getByLabelText('名稱')).toHaveFocus();
    expect(within(sheet).getByText('這個指令會以你的權限在 Mac 上執行')).toBeVisible();

    await user.type(within(sheet).getByLabelText('名稱'), 'my-tools');
    await user.type(within(sheet).getByLabelText('指令'), 'npx');
    await user.type(within(sheet).getByLabelText('引數'), '-y my-tools --root "My Projects"');
    await user.click(within(sheet).getByRole('button', { name: '新增環境變數' }));
    const key = within(sheet).getByLabelText('第 1 個環境變數的名稱');
    expect(key).toHaveFocus();
    await user.type(key, 'API_KEY');
    const value = within(sheet).getByLabelText('第 1 個環境變數的值');
    expect(value).toHaveAttribute('type', 'password');
    await user.type(value, SECRET);
    // A row left empty is ignored.
    await user.click(within(sheet).getByRole('button', { name: '新增環境變數' }));

    await user.click(within(sheet).getByRole('button', { name: '新增' }));
    await waitFor(() => expect(adds).toHaveLength(1));
    expect(adds[0]).toEqual({
      name: 'my-tools',
      transport: {
        stdio: {
          command: 'npx',
          args: ['-y', 'my-tools', '--root', 'My Projects'],
          env: { API_KEY: SECRET },
        },
      },
    });

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(await screen.findByText('已新增「my-tools」。')).toBeInTheDocument();
    const row = await serverRow('my-tools');
    expect(within(row).getByText('在 Mac 上執行')).toBeVisible();
    const details = await openServer(user, 'my-tools');
    expect(within(details).getByText('npx -y my-tools --root "My Projects"')).toBeVisible();
    expect(within(details).getByText('API_KEY')).toBeVisible();
    // Only the name of a secret ever comes back.
    expect(document.body.innerHTML).not.toContain(SECRET);
    const { servers } = await connection.client.call('mcp.list', null);
    expect(JSON.stringify(servers)).not.toContain(SECRET);
    unmount();
  });

  it('adds an address with headers, which accounts on the internet reach themselves', async () => {
    const { user, adds, sheet, unmount } = await openSheet();
    await user.type(within(sheet).getByLabelText('名稱'), 'tracker');
    await user.click(within(sheet).getByRole('radio', { name: 'HTTP' }));
    expect(within(sheet).queryByLabelText('指令')).toBeNull();
    expect(
      within(sheet).getByText('Mac 或區域網路上的位址經 Mac 轉接，其他位址由帳號自行連線'),
    ).toBeVisible();

    // The note follows the URL as typed, the way the daemon will route it.
    await user.type(within(sheet).getByLabelText('網址'), 'https://mcp.example.com/mcp');
    expect(within(sheet).getByText('帳號自行連線，標頭的值會交給帳號')).toBeVisible();
    expect(within(sheet).getByLabelText('網址')).toHaveAccessibleDescription(
      '帳號自行連線，標頭的值會交給帳號',
    );
    await user.click(within(sheet).getByRole('button', { name: '新增標頭' }));
    await user.type(within(sheet).getByLabelText('第 1 個標頭的名稱'), 'Authorization');
    await user.type(within(sheet).getByLabelText('第 1 個標頭的值'), `Bearer ${SECRET}`);
    await user.keyboard('{Enter}');

    await waitFor(() => expect(adds).toHaveLength(1));
    expect(adds[0]).toEqual({
      name: 'tracker',
      transport: {
        http: {
          url: 'https://mcp.example.com/mcp',
          headers: { Authorization: `Bearer ${SECRET}` },
        },
      },
    });
    const row = await serverRow('tracker');
    expect(within(row).getByText('帳號自行連線')).toBeVisible();
    const details = await openServer(user, 'tracker');
    expect(within(details).getByText('Authorization')).toBeVisible();
    expect(document.body.innerHTML).not.toContain(SECRET);
    unmount();
  });

  it('sends SSE servers as SSE', async () => {
    const { user, adds, sheet, unmount } = await openSheet();
    await user.type(within(sheet).getByLabelText('名稱'), 'nas');
    await user.click(within(sheet).getByRole('radio', { name: 'SSE' }));
    await user.type(within(sheet).getByLabelText('網址'), 'http://nas.local:9000/sse');
    expect(within(sheet).getByText('經 Mac 轉接，開啟的帳號能透過它連到這個服務')).toBeVisible();
    await user.click(within(sheet).getByRole('button', { name: '新增' }));
    await waitFor(() => expect(adds).toHaveLength(1));
    expect(adds[0]).toEqual({
      name: 'nas',
      transport: { sse: { url: 'http://nas.local:9000/sse', headers: {} } },
    });
    const row = await serverRow('nas');
    expect(within(row).getByText('經 Mac 轉接')).toBeVisible();
    unmount();
  });

  it('explains every problem in place before sending anything', async () => {
    const { user, adds, sheet, unmount } = await openSheet();
    await user.type(within(sheet).getByLabelText('名稱'), 'chrome-devtools');
    expect(within(sheet).getByText('已經有叫「chrome-devtools」的伺服器了。')).toBeVisible();
    await user.clear(within(sheet).getByLabelText('名稱'));
    await user.type(within(sheet).getByLabelText('名稱'), 'bad name');
    await user.type(within(sheet).getByLabelText('引數'), '--root "unfinished');
    await user.click(within(sheet).getByRole('button', { name: '新增環境變數' }));
    await user.type(within(sheet).getByLabelText('第 1 個環境變數的名稱'), '1BAD');
    await user.click(within(sheet).getByRole('button', { name: '新增環境變數' }));
    await user.type(within(sheet).getByLabelText('第 2 個環境變數的值'), 'orphan');

    await user.click(within(sheet).getByRole('button', { name: '新增' }));
    expect(within(sheet).getByText('名稱需要 1 到 64 個英文字母、數字、- 或 _。')).toBeVisible();
    expect(within(sheet).getByText('輸入要執行的指令。')).toBeVisible();
    expect(within(sheet).getByText('有引號沒有成對。')).toBeVisible();
    expect(
      within(sheet).getByText('名稱只能用英文字母、數字和 _，而且不能以數字開頭。'),
    ).toBeVisible();
    expect(within(sheet).getByText('替這個值加上名稱。')).toBeVisible();
    await waitFor(() => expect(within(sheet).getByLabelText('名稱')).toHaveFocus());
    expect(adds).toHaveLength(0);

    await user.click(within(sheet).getByRole('radio', { name: 'HTTP' }));
    expect(within(sheet).getByText('輸入以 http:// 或 https:// 開頭的網址。')).toBeVisible();
    unmount();
  });

  it('removes a row and moves focus to the next one', async () => {
    const { user, sheet, unmount } = await openSheet();
    await user.click(within(sheet).getByRole('button', { name: '新增環境變數' }));
    await user.click(within(sheet).getByRole('button', { name: '新增環境變數' }));
    await user.type(within(sheet).getByLabelText('第 2 個環境變數的名稱'), 'SECOND');
    await user.click(within(sheet).getByRole('button', { name: '移除第 1 個環境變數' }));
    const remaining = within(sheet).getByLabelText('第 1 個環境變數的名稱');
    expect(remaining).toHaveValue('SECOND');
    await waitFor(() => expect(remaining).toHaveFocus());
    await user.click(within(sheet).getByRole('button', { name: '移除第 1 個環境變數' }));
    await waitFor(() =>
      expect(within(sheet).getByRole('button', { name: '新增環境變數' })).toHaveFocus(),
    );
    unmount();
  });

  it('shows a refusal that isn’t about one field above the form', async () => {
    const { user, sheet, unmount } = await openSheet(
      new DaemonError(apiError('internal', 'could not write the settings')),
    );
    await user.type(within(sheet).getByLabelText('名稱'), 'my-tools');
    await user.type(within(sheet).getByLabelText('指令'), 'npx');
    await user.click(within(sheet).getByRole('button', { name: '新增' }));
    expect(await within(sheet).findByText('發生了未預期的問題')).toBeVisible();
    expect(screen.getByRole('dialog', { name: '新增 MCP 伺服器' })).toBeVisible();
    unmount();
  });
});
