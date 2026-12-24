import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { settled } from '@/features/grants/grantTestKit';
import { grantKeys } from '@/features/grants/useGrants';
import { StorePage } from '@/features/store/StorePage';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type {
  InstalledPlugins as InstalledList,
  PluginAbility,
  PluginGrant,
  PluginGrants,
} from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './InstalledPlugins';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const EXPORTER = pluginIdOf('chat-export');
const ASKED = '現在更新「對話匯出」？';
const CERTAIN = '更新會結束正在進行的遠端服務。';
const UNSURE = '不確定有沒有遠端服務正在進行；有的話，更新會結束它。';
/** What the app says of a plugin that can host sessions; none of the samples can. */
const HOSTS_SESSIONS: PluginAbility = {
  scope: 'sessions.host',
  host: null,
  text: '每次經你同意後，讓另一台電腦操作這台電腦上的 Claude Manager',
  why: null,
};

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

/** The list with 「對話匯出」 as a plugin that can host sessions. */
function withHost(list: InstalledList): InstalledList {
  return {
    ...list,
    plugins: list.plugins.map((plugin) => {
      if (plugin.id !== EXPORTER) return plugin;
      const { abilities } = plugin;
      return { ...plugin, abilities: { ...abilities, does: [...abilities.does, HOSTS_SESSIONS] } };
    }),
  };
}

/** The mock daemon, where `read` says which are open; remembers the updates it was asked for. */
function connectReading(read: () => Promise<PluginGrants>) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  const updates: unknown[] = [];
  const respond: Call = async (method, params) => {
    if (method === 'plugin.grants') return read();
    if (method === 'plugin.update') updates.push(params);
    const result = await original(method, params);
    return method === 'plugin.list' ? withHost(result as InstalledList) : result;
  };
  vi.spyOn(connection.client, 'call').mockImplementation(respond as typeof connection.client.call);
  return { connection, updates };
}

/** The mock daemon with `grants` open. */
const connectWith = (grants: PluginGrant[]) => connectReading(() => Promise.resolve({ grants }));

async function pluginRow(name: string) {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

/** The card of 「對話匯出」 in the store's list. */
async function exporterCard() {
  const list = await screen.findByRole('region', { name: '熱門插件' });
  const title = within(list).getByRole('heading', { level: 3, name: '對話匯出' });
  const card = title.closest('article');
  if (!card) throw new Error('no card');
  return card;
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
    expect(within(asked).getByText(CERTAIN)).toBeVisible();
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
    const card = await exporterCard();
    await waitFor(() => expect(queryClient.getQueryData(grantKeys.open)).toBeDefined());

    await user.click(within(card).getByRole('button', { name: '更新「對話匯出」' }));
    const asked = await screen.findByRole('alertdialog', { name: '現在更新「對話匯出」？' });
    expect(updates).toEqual([]);
    await user.click(within(asked).getByRole('button', { name: '更新' }));
    await waitFor(() => expect(updates).toEqual([{ plugin: EXPORTER }]));
    unmount();
  });
});

describe('an update pressed while nobody can say whether there is a session', () => {
  const never = () => new Promise<PluginGrants>(() => {});
  const failing = () => Promise.reject(new DaemonError(apiError('disconnected', 'down')));
  const pass = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));

  afterEach(() => {
    vi.useRealTimers();
  });

  /** 「立即更新」 pressed for 「對話匯出」 before the list of sessions has come. */
  async function pressEarly() {
    let settle = (_: PluginGrants | Promise<PluginGrants>) => {};
    const answered = new Promise<PluginGrants>((resolve) => {
      settle = resolve;
    });
    const { connection, updates } = connectReading(() => answered);
    const { unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const button = within(await pluginRow('對話匯出')).getByRole('button', { name: '立即更新' });
    vi.useFakeTimers();
    fireEvent.click(button);
    return {
      unmount,
      updates,
      button,
      answer: async (grants: PluginGrants | Promise<PluginGrants>) => {
        settle(grants);
        await pass(0);
      },
    };
  }

  it('asks first where there turns out to be one', async () => {
    const { updates, answer, unmount } = await pressEarly();
    await answer({ grants: [sessionOf('chat-export')] });
    const asked = screen.getByRole('alertdialog', { name: ASKED });
    expect(within(asked).getByText(CERTAIN)).toBeInTheDocument();
    expect(updates).toEqual([]);
    unmount();
  });

  it('updates where there turns out to be none, once however often it was pressed', async () => {
    const { updates, button, answer, unmount } = await pressEarly();
    fireEvent.click(button);
    await answer({ grants: [sessionOf('side-by-side')] });
    expect(updates).toEqual([{ plugin: EXPORTER }]);
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('asks first where that can’t be read, and updates once the person agrees', async () => {
    const { updates, answer, unmount } = await pressEarly();
    await answer(failing());
    const asked = screen.getByRole('alertdialog', { name: ASKED });
    expect(within(asked).getByText(UNSURE)).toBeInTheDocument();
    expect(updates).toEqual([]);
    fireEvent.click(within(asked).getByRole('button', { name: '更新' }));
    await pass(0);
    expect(updates).toEqual([{ plugin: EXPORTER }]);
    unmount();
  });

  it('asks within a second where no answer comes', async () => {
    const { updates, unmount } = await pressEarly();
    await pass(1_000);
    const asked = screen.getByRole('alertdialog', { name: ASKED });
    expect(within(asked).getByText(UNSURE)).toBeInTheDocument();
    expect(updates).toEqual([]);
    unmount();
  });

  it.each([
    { there: 'one', grants: [sessionOf('chat-export')], sent: [] },
    { there: 'none', grants: [], sent: [{ plugin: EXPORTER }] },
  ])('ends no session unasked once its page is closed: $there', async ({ grants, sent }) => {
    const { updates, answer, unmount } = await pressEarly();
    unmount();
    await answer({ grants });
    expect(updates).toEqual(sent);
  });

  it('reads again a list that could not be read, and asks only with a reason to', async () => {
    const read = vi.fn(never).mockImplementationOnce(failing);
    const { connection, updates } = connectReading(read);
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const exporter = await pluginRow('對話匯出');
    await waitFor(() => expect(read).toHaveBeenCalled());
    read.mockResolvedValue({ grants: [] });
    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    await waitFor(() => expect(updates).toEqual([{ plugin: EXPORTER }]));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('does not go by a list from before the connection was lost', async () => {
    const read = vi.fn(() => Promise.resolve<PluginGrants>({ grants: [] }));
    const { connection, updates } = connectReading(read);
    const { user, queryClient, unmount } = renderWithProviders(<InstalledPlugins />, {
      connection,
    });
    const exporter = await pluginRow('對話匯出');
    await settled(queryClient);
    read.mockImplementation(never);
    act(() => connection.scenarios.dropConnection(0));
    await waitFor(() => expect(queryClient.isFetching({ queryKey: grantKeys.open })).toBe(1));
    read.mockResolvedValue({ grants: [sessionOf('chat-export')] });
    await user.click(within(exporter).getByRole('button', { name: '立即更新' }));
    await screen.findByRole('alertdialog', { name: ASKED });
    expect(updates).toEqual([]);
    unmount();
  });

  it('holds up no plugin that can host none', async () => {
    const { connection, updates } = connectReading(never);
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const radar = await pluginRow('額度雷達');
    await user.click(within(radar).getByRole('button', { name: '立即更新' }));
    await waitFor(() => expect(updates).toEqual([{ plugin: pluginIdOf('quota-radar') }]));
    expect(screen.queryByRole('alertdialog')).toBeNull();
    unmount();
  });

  it('asks first from the store’s card too', async () => {
    const { connection, updates } = connectReading(failing);
    const { user, unmount } = renderWithProviders(<StorePage />, {
      connection,
      route: '/store',
      path: '/store',
    });
    const card = await exporterCard();
    await user.click(await within(card).findByRole('button', { name: '更新「對話匯出」' }));
    await screen.findByRole('alertdialog', { name: ASKED });
    expect(updates).toEqual([]);
    unmount();
  });
});
