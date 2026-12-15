import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { usePluginOpenRequests } from '@/features/plugins/frame/useOpenRequests';
import { pluginKeys } from '@/features/plugins/installed/usePlugins';
import type { PluginNoticeTarget } from '@/ipc/client';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import { queryKeys } from '@/ipc/queryKeys';
import type { AuthStatus, DaemonEvent, InstalledPlugins, PluginNotice } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NOTICE_TIMEOUT, noticeBoard } from './noticeBoard';
import { PluginNotices } from './PluginNotices';

/** Not installed: nothing it sends can open. */
const WEATHER = '5f0c8a52-7c1e-4b0e-9a56-00000000a001';
/** Installed in the mock, on and running, with one page in the sidebar: `main`. */
const RADAR = pluginIdOf('quota-radar');

function notice(fields: Partial<PluginNotice> = {}): PluginNotice {
  return {
    plugin: WEATHER,
    slug: 'weather-helper',
    name: '天氣小幫手',
    title: '下午有雷陣雨',
    body: '出門記得帶傘。',
    page: 'forecast',
    at: new Date().toISOString(),
    ...fields,
  };
}

function radar(fields: Partial<PluginNotice> = {}): PluginNotice {
  return notice({
    plugin: RADAR,
    slug: 'quota-radar',
    name: '額度雷達',
    title: '本週額度已用 80%',
    body: '照目前的速度，週四下午就會用完。',
    page: 'main',
    ...fields,
  });
}

/** The notifications as the main window has them: beside what shows plugins' pages. */
function WithPages() {
  usePluginOpenRequests();
  return <PluginNotices />;
}

/** Lets a test send an event to the app as if the background service had sent it. */
function eventFeed(connection: MockConnection) {
  const listeners = new Set<(event: DaemonEvent) => void>();
  const subscribe = connection.client.subscribe;
  connection.client.subscribe = (listener) => {
    listeners.add(listener);
    const stop = subscribe(listener);
    return () => {
      listeners.delete(listener);
      stop();
    };
  };
  return (event: DaemonEvent) => {
    for (const listener of listeners) listener(event);
  };
}

/**
 * The region, once it hears of clicked system notifications and knows the installed plugins;
 * `withPages`, beside what shows plugins' pages, as in the main window.
 */
async function setup({
  isSeen = true,
  withPages = false,
  prepare,
}: {
  isSeen?: boolean;
  withPages?: boolean;
  prepare?: (connection: MockConnection) => void;
} = {}) {
  const focus = vi.spyOn(document, 'hasFocus').mockReturnValue(isSeen);
  const connection = createMockConnection({ live: false, latency: 0 });
  const send = eventFeed(connection);
  prepare?.(connection);
  let clicked: ((target: PluginNoticeTarget) => void) | undefined;
  connection.host.onPluginNoticeOpened = (listener) => {
    clicked = listener;
    return () => {
      clicked = undefined;
    };
  };
  const view = renderWithProviders(withPages ? <WithPages /> : <PluginNotices />, { connection });
  await waitFor(() => expect(clicked).toBeDefined());
  await waitFor(() => expect(view.queryClient.getQueryData(pluginKeys.list)).toBeDefined());
  const notify = (data: PluginNotice = notice()) =>
    act(() => send({ event: 'plugin.notified', data }));
  /** As if the person clicked one of the system's notifications. */
  const clickSystemNotice = (target: PluginNoticeTarget) => act(() => clicked?.(target));
  const comeBack = () => {
    focus.mockReturnValue(true);
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
  };
  return { ...view, notify, clickSystemNotice, comeBack, send };
}

async function findToast(name: string) {
  const region = await screen.findByRole('region', { name: '插件通知' });
  const toast = (await within(region).findByText(name)).closest('[role="alertdialog"]');
  if (!(toast instanceof HTMLElement)) throw new Error('no toast');
  return within(toast);
}

afterEach(() => {
  noticeBoard.clear();
  vi.restoreAllMocks();
});

describe('a plugin’s notification while the window is in front', () => {
  it('comes under the plugin’s name, marked as a plugin’s, before its words', async () => {
    const { notify } = await setup();
    notify();
    const toast = await findToast('天氣小幫手');
    expect(toast.getByText('插件')).toBeInTheDocument();
    expect(toast.getByText('下午有雷陣雨')).toBeInTheDocument();
    expect(toast.getByText('出門記得帶傘。')).toBeInTheDocument();
    expect(screen.getByRole('alertdialog', { name: '天氣小幫手 插件' })).toBeInTheDocument();
  });

  it('shows the newest three of a plugin and counts the rest, apart from other plugins', async () => {
    const { notify } = await setup();
    for (const count of [1, 2, 3, 4, 5]) notify(notice({ title: `第 ${count} 則` }));
    const toast = await findToast('天氣小幫手');
    expect(toast.getAllByText(/^第 \d 則$/).map((title) => title.textContent)).toEqual([
      '第 5 則',
      '第 4 則',
      '第 3 則',
    ]);
    expect(toast.getByText('還有 2 則')).toBeInTheDocument();

    notify(radar());
    const other = await findToast('額度雷達');
    expect(other.getByText('本週額度已用 80%')).toBeInTheDocument();
    expect(other.queryByText(/還有/)).toBeNull();
    expect(screen.getAllByRole('alertdialog')).toHaveLength(2);
  });

  it('keeps the plugin’s words plain, without what hides or turns text around', async () => {
    const { notify } = await setup();
    notify(
      notice({
        name: '\u202e天氣小幫手\u0007',
        title: 'Rain\u0007 at\n5\u2066pm',
        body: `Z${'\u0301'.repeat(30)}\n\n\n\nStay dry.`,
      }),
    );
    const toast = await findToast('天氣小幫手');
    expect(toast.getByText('Rain at 5pm')).toBeInTheDocument();
    const body = 'Z\u0301\u0301\u0301\u0301\nStay dry.';
    expect(toast.getByText((_, element) => element?.textContent === body)).toBeInTheDocument();
  });

  it('opens the page “Open” would when pressed, a sidebar page in the content area', async () => {
    const { notify, user, router } = await setup({ withPages: true });
    notify(radar({ page: 'no-such-page' }));
    const toast = await findToast('額度雷達');
    await user.click(await toast.findByRole('button', { name: '本週額度已用 80%' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/quota-radar/main'));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('opens nothing once its plugin is turned off, in the window or from the system', async () => {
    const { notify, user, router, connection, clickSystemNotice } = await setup({
      withPages: true,
    });
    notify(radar());
    const toast = await findToast('額度雷達');
    await toast.findByRole('button', { name: '本週額度已用 80%' });
    await act(() => connection.client.call('plugin.setEnabled', { plugin: RADAR, enabled: false }));
    await waitFor(() =>
      expect(toast.queryByRole('button', { name: '本週額度已用 80%' })).toBeNull(),
    );
    await user.click(toast.getByText('本週額度已用 80%'));
    clickSystemNotice({ plugin: RADAR, page: 'main' });
    await act(async () => {});
    expect(router.state.location.pathname).toBe('/');
  });

  it('offers nothing to press but closing for a plugin that isn’t installed', async () => {
    const { notify } = await setup({ withPages: true });
    notify();
    const toast = await findToast('天氣小幫手');
    expect(toast.getAllByRole('button').map((button) => button.getAttribute('aria-label'))).toEqual(
      ['關閉'],
    );
  });

  it('can be reached with F6 and then Tab, like a landmark', async () => {
    const user = userEvent.setup();
    const { notify } = await setup();
    notify();
    await findToast('天氣小幫手');
    await user.keyboard('{F6}');
    const region = screen.getByRole('region', { name: '插件通知' });
    await waitFor(() => expect(region).toHaveFocus());
    await user.tab();
    expect(screen.getByRole('alertdialog', { name: '天氣小幫手 插件' })).toHaveFocus();
  });

  it('stays its whole time again after each newer one', async () => {
    const { notify } = await setup();
    vi.useFakeTimers();
    try {
      notify(notice({ title: '第 1 則' }));
      await act(() => vi.advanceTimersByTimeAsync(NOTICE_TIMEOUT - 2000));
      notify(notice({ title: '第 2 則' }));
      await act(() => vi.advanceTimersByTimeAsync(NOTICE_TIMEOUT - 2000));
      expect(screen.getByRole('alertdialog')).toBeInTheDocument();
      await act(() => vi.advanceTimersByTimeAsync(2500));
      expect(screen.queryByRole('alertdialog')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('a plugin’s notification and who is signed in', () => {
  it('comes under the name the app shows now, which follows its language', async () => {
    const { notify, queryClient } = await setup();
    notify(radar());
    await findToast('額度雷達');
    act(() =>
      queryClient.setQueryData<InstalledPlugins>(pluginKeys.list, (list) =>
        list
          ? {
              ...list,
              plugins: list.plugins.map((plugin) =>
                plugin.id === RADAR ? { ...plugin, name: '额度雷达' } : plugin,
              ),
            }
          : list,
      ),
    );
    expect(await screen.findByRole('alertdialog', { name: '额度雷达 插件' })).toBeInTheDocument();
  });

  it('goes when someone else signs in', async () => {
    const { notify, send, queryClient } = await setup();
    notify(radar());
    await findToast('額度雷達');
    await waitFor(() => expect(queryClient.getQueryData(queryKeys.auth)).toBeDefined());
    const status = queryClient.getQueryData<AuthStatus>(queryKeys.auth);
    const user = status?.user;
    if (!status || !user) throw new Error('signed in');
    // The server out of reach: nothing goes.
    act(() =>
      send({ event: 'auth.changed', data: { ...status, offlineSince: new Date().toISOString() } }),
    );
    expect(screen.getByRole('alertdialog', { name: '額度雷達 插件' })).toBeInTheDocument();
    act(() => send({ event: 'auth.changed', data: { ...status, user: { ...user, id: 'other' } } }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  });

  it('kept for later goes with the person who signs out', async () => {
    const shown = vi.fn(async () => false);
    const first = await setup({
      isSeen: false,
      prepare: (connection) => {
        connection.host.showPluginNotice = shown;
      },
    });
    first.notify(radar());
    await waitFor(() => expect(shown).toHaveBeenCalledTimes(1));
    // Signing out takes the app, and its notifications, away.
    first.unmount();

    const { comeBack } = await setup({ isSeen: false });
    comeBack();
    await act(async () => {});
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });
});

describe('a plugin’s notification while the window is not in front', () => {
  it('goes to the system, titled for the plugin, and not into the window', async () => {
    const shown = vi.fn(async () => true);
    const { notify, comeBack } = await setup({
      isSeen: false,
      prepare: (connection) => {
        connection.host.showPluginNotice = shown;
      },
    });
    notify(notice({ title: 'Rain\u0007 at 5pm' }));
    await waitFor(() =>
      expect(shown).toHaveBeenCalledWith({
        plugin: WEATHER,
        name: '天氣小幫手',
        title: 'Rain at 5pm',
        body: '出門記得帶傘。',
        page: 'forecast',
      }),
    );
    comeBack();
    await act(async () => {});
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('waits for the window where the system shows none, as on Windows', async () => {
    const shown = vi.fn(async () => false);
    const { notify, comeBack } = await setup({
      isSeen: false,
      prepare: (connection) => {
        connection.host.showPluginNotice = shown;
      },
    });
    notify(notice({ title: '第 1 則' }));
    notify(notice({ title: '第 2 則' }));
    await waitFor(() => expect(shown).toHaveBeenCalledTimes(2));
    await act(async () => {});
    expect(screen.queryByRole('alertdialog')).toBeNull();

    comeBack();
    const toast = await findToast('天氣小幫手');
    expect(toast.getAllByText(/^第 \d 則$/).map((title) => title.textContent)).toEqual([
      '第 2 則',
      '第 1 則',
    ]);
  });

  it('opens the page “Open” would when its system notification is clicked', async () => {
    const { router, clickSystemNotice } = await setup({ isSeen: false, withPages: true });
    clickSystemNotice({ plugin: WEATHER, page: 'forecast' });
    await act(async () => {});
    expect(router.state.location.pathname).toBe('/');
    clickSystemNotice({ plugin: RADAR });
    await waitFor(() => expect(router.state.location.pathname).toBe('/plugins/quota-radar/main'));
  });
});
