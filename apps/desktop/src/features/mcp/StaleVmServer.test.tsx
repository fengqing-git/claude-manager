import { screen, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { initialMcpServers } from '@/ipc/mock/mcp';
import type { McpServer } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { McpPage } from './McpPage';

const STALE = 'This VM MCP entry could not be refreshed; showing its last known settings.';
const UNSUPPORTED = 'This VM MCP configuration is unsupported or could not be read safely.';

/** Work's vm-tools was missed by the last scan; Research's has a real fault. */
function connectionWithVmStates() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const servers = initialMcpServers().map(
    (server): McpServer =>
      server.id === `vm:${ids.work}:user:vm-tools`
        ? { ...server, problem: STALE, isStale: true }
        : server.id === `vm:${ids.research}:user:vm-tools`
          ? { ...server, problem: UNSUPPORTED }
          : server,
  );
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) =>
    method === 'mcp.list'
      ? { servers: structuredClone(servers) }
      : call(method as never, params as never)) as typeof connection.client.call;
  return connection;
}

async function vmRows() {
  const owned = async (name: string) => {
    const list = await screen.findByRole('list', { name: `${name} 的伺服器` }, { timeout: 3000 });
    const row = within(list).getByRole('button', { name: 'vm-tools' }).closest('li');
    if (!row) throw new Error(`no vm-tools row for ${name}`);
    return row;
  };
  return { work: await owned('Work'), research: await owned('Research') };
}

async function openSheet(user: UserEvent, row: HTMLElement) {
  const target = within(row)
    .getAllByRole('button')
    .find((button) => button.textContent === 'vm-tools');
  if (!target) throw new Error('no vm-tools button');
  await user.click(target);
  return screen.findByRole('dialog', { name: 'vm-tools' });
}

function rowNames() {
  return within(screen.getByRole('list', { name: 'MCP 伺服器' }))
    .getAllByRole('listitem')
    .map((row) => row.querySelector('p button')?.textContent);
}

describe('VM servers the last scan missed', () => {
  it('says calmly that a missed server shows its last known settings, unlike a broken one', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<McpPage />, { connection: connectionWithVmStates() });
    const { work, research } = await vmRows();

    expect(within(work).getByText('上次的結果')).toBeVisible();
    expect(within(work).getByText('掃描逾時，稍後自動重試')).toBeVisible();
    expect(within(work).queryByText('無法使用')).toBeNull();
    expect(within(work).queryByText('帳號目前用不到這個伺服器')).toBeNull();
    expect(work).not.toHaveTextContent('修正 Claude Code 設定');
    expect(work).not.toHaveAttribute('data-problem');

    expect(within(research).getByText('無法使用')).toBeVisible();
    expect(within(research).getByText('帳號目前用不到這個伺服器')).toBeVisible();
    expect(
      within(research).getByText('在來源帳號的沙箱裡修正 Claude Code 設定後，這裡會自動更新。'),
    ).toBeVisible();
    expect(within(research).queryByText('上次的結果')).toBeNull();

    // Linux servers stay in their account's group, never among this computer's.
    expect(rowNames()).not.toContain('vm-tools');
    expect(document.body.textContent).not.toMatch(/\bVM\b/);
    unmount();
  });

  it('explains the last known settings in the sheet, without fixes or English details', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<McpPage />, {
      connection: connectionWithVmStates(),
    });
    const sheet = await openSheet(user, (await vmRows()).work);
    expect(within(sheet).getByText('顯示的是上次讀到的設定')).toBeVisible();
    expect(sheet).toHaveTextContent('最近一次掃描帳號「Work」的沙箱時逾時');
    expect(sheet).toHaveTextContent('完成後這裡會跟著更新');
    expect(within(sheet).queryByText('帳號目前用不到這個伺服器')).toBeNull();
    expect(within(sheet).queryByRole('button', { name: '詳細資訊' })).toBeNull();
    expect(sheet).not.toHaveTextContent(STALE);
    // The account can still turn it off while it is shown from the last scan.
    expect(within(sheet).getByRole('switch', { name: 'Work 可以使用' })).toBeEnabled();
    unmount();
  });

  it('keeps the current explanation for a broken server’s sheet', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<McpPage />, {
      connection: connectionWithVmStates(),
    });
    const sheet = await openSheet(user, (await vmRows()).research);
    expect(within(sheet).getByText('帳號目前用不到這個伺服器')).toBeVisible();
    expect(within(sheet).queryByText('顯示的是上次讀到的設定')).toBeNull();
    await user.click(within(sheet).getByRole('button', { name: '詳細資訊' }));
    expect(await within(sheet).findByText(UNSUPPORTED)).toBeVisible();
    unmount();
  });

  it('reads in English', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<McpPage />, {
      connection: connectionWithVmStates(),
      language: 'en',
    });
    const targets = await screen.findAllByRole('button', { name: 'vm-tools' }, { timeout: 3000 });
    const work = targets
      .map((target) => target.closest('li'))
      .find((row) => row && within(row).queryByText('Last known'));
    if (!work) throw new Error('no stale row');
    expect(within(work).getByText('Scan timed out; retrying soon')).toBeVisible();
    unmount();
  });
});
