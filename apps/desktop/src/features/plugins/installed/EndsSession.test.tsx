import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { grantKeys } from '@/features/grants/useGrants';
import { StorePage } from '@/features/store/StorePage';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type { PluginGrant } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './InstalledPlugins';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const EXPORTER = pluginIdOf('chat-export');

/** Someone operating this computer through `slug`, as its plugin let them. */
function sessionOf(slug: string): PluginGrant {
  return {
    id: 'grant-1',
    plugin: pluginIdOf(slug),
    slug,
    name: slug,
    peerLabel: 'Mia Chen',
    state: 'active',
    connected: true,
    requestedAt: '2026-12-18T10:00:00Z',
    allowedAt: '2026-12-18T10:00:08Z',
    startedAt: '2026-12-18T10:00:21Z',
    until: '2026-12-18T18:00:00Z',
  };
}

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

/** The mock daemon, with `grants` open; remembers the updates it was asked for. */
function connectWith(grants: PluginGrant[]): { connection: MockConnection; updates: unknown[] } {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  const updates: unknown[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation(((method: MethodName, params: unknown) => {
    if (method === 'plugin.grants') return Promise.resolve({ grants });
    if (method === 'plugin.update') updates.push(params);
    return original(method, params);
  }) as typeof connection.client.call);
  return { connection, updates };
}

async function pluginRow(name: string) {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

describe('an update that ends a session', () => {
  it('asks first on 已安裝, and updates only once the person agrees', async () => {
    const { connection, updates } = connectWith([sessionOf('chat-export')]);
    const { user, queryClient, unmount } = renderWithProviders(<InstalledPlugins />, {
      connection,
    });
    const exporter = await pluginRow('對話匯出');
    await waitFor(() => expect(queryClient.getQueryData(grantKeys.open)).toBeDefined());

    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    const asked = await screen.findByRole('alertdialog', { name: '現在更新「對話匯出」？' });
    expect(within(asked).getByText('更新會結束正在進行的遠端服務。')).toBeVisible();
    expect(within(asked).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(asked).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(updates).toEqual([]);

    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    const again = await screen.findByRole('alertdialog', { name: '現在更新「對話匯出」？' });
    await user.click(within(again).getByRole('button', { name: '更新' }));
    await waitFor(() => expect(updates).toEqual([{ plugin: EXPORTER }]));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    // 「立即更新」 went with the update, so the keyboard comes back to the row's menu.
    const menu = within(exporter).getByRole('button', { name: '「對話匯出」的動作' });
    await waitFor(() => expect(menu).toHaveFocus());
    unmount();
  });

  it('updates at once a plugin whose session is not under way', async () => {
    const { connection, updates } = connectWith([sessionOf('side-by-side')]);
    const { user, queryClient, unmount } = renderWithProviders(<InstalledPlugins />, {
      connection,
    });
    const exporter = await pluginRow('對話匯出');
    await waitFor(() => expect(queryClient.getQueryData(grantKeys.open)).toBeDefined());
    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    await waitFor(() => expect(updates).toEqual([{ plugin: EXPORTER }]));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('asks first from the store’s card too', async () => {
    const { connection, updates } = connectWith([sessionOf('chat-export')]);
    const { user, queryClient, unmount } = renderWithProviders(<StorePage />, {
      connection,
      route: '/store',
      path: '/store',
    });
    const list = await screen.findByRole('region', { name: '熱門插件' });
    await waitFor(() => expect(queryClient.getQueryData(grantKeys.open)).toBeDefined());
    const card = within(list)
      .getByRole('heading', { level: 3, name: '對話匯出' })
      .closest('article');
    if (!card) throw new Error('no card');

    await user.click(within(card).getByRole('button', { name: '更新「對話匯出」' }));
    const asked = await screen.findByRole('alertdialog', { name: '現在更新「對話匯出」？' });
    expect(updates).toEqual([]);
    await user.click(within(asked).getByRole('button', { name: '更新' }));
    await waitFor(() => expect(updates).toEqual([{ plugin: EXPORTER }]));
    unmount();
  });
});
