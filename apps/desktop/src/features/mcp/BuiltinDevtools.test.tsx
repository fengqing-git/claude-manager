import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { initialMcpServers } from '@/ipc/mock/mcp';
import { queryKeys } from '@/ipc/queryKeys';
import type { McpServer } from '@/ipc/types';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { McpPage } from './McpPage';

function connectionWithDevtools(withHost = true, guestBrowser = false) {
  const connection = createMockConnection({ live: false, latency: 0, guestBrowser });
  let builtin: McpServer = {
    id: 'builtin:chrome-devtools',
    name: 'cm-chrome-devtools',
    source: 'builtIn',
    route: 'thisComputer',
    transport: { stdio: { command: 'bundled-chrome-devtools', args: [], envNames: [] } },
    disabledFor: [ids.work, ids.personal, ids.clientA, ids.research],
  };
  const existing = initialMcpServers();
  const calls: { method: string; params: unknown }[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    calls.push({ method, params });
    if (method === 'mcp.list') {
      return { servers: [structuredClone(builtin), ...(withHost ? existing : [])] };
    }
    if (method === 'mcp.setEnabled') {
      const update = params as { server: string; instance: string; enabled: boolean };
      if (update.server === builtin.id) {
        builtin = {
          ...builtin,
          disabledFor: update.enabled
            ? builtin.disabledFor.filter((id) => id !== update.instance)
            : [...builtin.disabledFor, update.instance],
        };
        return structuredClone(builtin);
      }
    }
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return { connection, calls, existing };
}

async function builtinRow() {
  const buttons = await screen.findAllByRole('button', { name: 'Chrome DevTools' });
  const row = buttons
    .map((button) => button.closest('li'))
    .find((item) => item && within(item).queryByText('Claude Manager 內建'));
  if (!row) throw new Error('missing built-in browser MCP row');
  return row;
}

describe('built-in Chrome DevTools MCP', () => {
  it.each(['windows'] as const)(
    'keeps host control separate and grants only the chosen account on %s',
    async (platform) => {
      pretendPlatform(platform);
      const { connection, calls, existing } = connectionWithDevtools();
      const before = structuredClone(existing);
      const { user, unmount } = renderWithProviders(<McpPage />, { connection });
      const row = await builtinRow();
      expect(within(row).getByText('帳號的受管瀏覽器')).toBeVisible();
      expect(within(row).getByText('沒有帳號可以使用')).toBeVisible();
      expect(await screen.findByRole('region', { name: '控制這台電腦' })).toBeVisible();
      expect(screen.getAllByRole('button', { name: 'chrome-devtools' })).toHaveLength(1);
      expect(screen.getAllByRole('button', { name: 'Chrome DevTools' })).toHaveLength(1);

      await user.click(within(row).getByRole('button', { name: 'Chrome DevTools' }));
      const sheet = await screen.findByRole('dialog', { name: 'Chrome DevTools' });
      expect(within(sheet).getByText(/自己的 Claude Manager 瀏覽器/)).toBeVisible();
      expect(within(sheet).queryByText(/完整控制這台/)).toBeNull();
      expect(within(sheet).queryByRole('button', { name: '移除…' })).toBeNull();
      for (const name of ['Work', 'Personal', 'Client A', 'Research']) {
        expect(within(sheet).getByRole('switch', { name: `${name} 可以使用` })).not.toBeChecked();
      }
      await user.click(within(sheet).getByRole('switch', { name: 'Research 可以使用' }));
      await waitFor(() =>
        expect(within(sheet).getByRole('switch', { name: 'Research 可以使用' })).toBeChecked(),
      );
      expect(within(sheet).getByRole('switch', { name: 'Work 可以使用' })).not.toBeChecked();
      expect(calls.filter((entry) => entry.method === 'mcp.setEnabled')).toEqual([
        {
          method: 'mcp.setEnabled',
          params: { server: 'builtin:chrome-devtools', instance: ids.research, enabled: true },
        },
      ]);
      expect(existing).toEqual(before);
      unmount();
    },
  );

  it('is not offered with the team browser, which leaves no account browser to drive', async () => {
    pretendPlatform('mac');
    const { connection } = connectionWithDevtools(true, true);
    const { queryClient, unmount } = renderWithProviders(<McpPage />, { connection });
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.guestBrowser)).toBe(true));
    expect(await screen.findByRole('region', { name: '控制這台電腦' })).toBeVisible();
    expect(screen.queryByRole('button', { name: 'Chrome DevTools' })).toBeNull();
    // Turned off again, the account browser is back, and so is the server that drives it.
    connection.scenarios.guestBrowser(false);
    expect(await builtinRow()).toBeVisible();
    unmount();
  });

  it('does not request host permissions when only browser control is present', async () => {
    const { connection, calls } = connectionWithDevtools(false);
    const { unmount } = renderWithProviders(<McpPage />, { connection });
    await builtinRow();
    expect(screen.queryByText('控制這台電腦')).toBeNull();
    expect(calls.some((entry) => entry.method === 'host.status')).toBe(false);
    unmount();
  });
});
