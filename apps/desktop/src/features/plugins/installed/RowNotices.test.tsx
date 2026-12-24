import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { InstalledPlugin, PluginFailedUpdate, PluginProgress } from '@/ipc/types';
import { daemonFeed } from '@/test/daemonFeed';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './InstalledPlugins';

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

const MENU = '「對話匯出」的動作';
const RUNNING = '正在更新到 2.3.0';

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

/** An update asked for in the row goes on until 「取消」 stops it. */
function holdUpdates({ client }: MockConnection): void {
  const call = client.call.bind(client) as Call;
  let stop = () => {};
  vi.spyOn(client, 'call').mockImplementation(((method: MethodName, params: unknown) => {
    if (method === 'plugin.cancel') stop();
    if (method !== 'plugin.update') return call(method, params);
    return new Promise<unknown>((_, reject) => {
      stop = () => reject(new DaemonError(apiError('cancelled', 'stopped')));
    });
  }) as typeof client.call);
}

/** The row of 「對話匯出」, which has an update; `tell` says what became of it since. */
async function showRow() {
  window.history.replaceState(null, '', '/?plugins=all');
  const connection = createMockConnection({ live: false, latency: 0 });
  const list = await connection.client.call('plugin.list', null);
  holdUpdates(connection);
  const { ready, send } = daemonFeed(connection);
  const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
  await ready;
  const title = await screen.findByText('對話匯出', { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error('no row for 對話匯出');
  return {
    user,
    unmount,
    row,
    button: (name: string) => within(row).findByRole('button', { name }),
    tell: (change: Partial<InstalledPlugin>) => {
      const plugins = list.plugins.map((plugin) =>
        plugin.slug === 'chat-export' ? { ...plugin, ...change } : plugin,
      );
      send({ event: 'plugin.changed', data: { ...list, plugins } });
    },
    tellProgress: (progress: Omit<PluginProgress, 'slug'>) =>
      send({ event: 'plugin.progress', data: { slug: 'chat-export', ...progress } }),
  };
}

function failedFor(reason: PluginFailedUpdate['reason']): PluginFailedUpdate {
  return { version: '2.3.0', build: 1, at: new Date().toISOString(), reason };
}

describe('what a screen reader says of an update', () => {
  it('names the version once, and leaves how far it is to the progress bar', async () => {
    const { row, tell, tellProgress, unmount } = await showRow();
    const said = () =>
      within(row)
        .getAllByRole('status')
        .map((status) => status.textContent);
    expect(said()).toEqual(['2.3.0 會在背景自動更新']);

    tell({ updating: true });
    const bar = await within(row).findByRole('progressbar', { name: RUNNING });
    expect(bar).toHaveAttribute('aria-valuetext', '準備中');
    expect(said()).toEqual([RUNNING]);
    const steps = [
      { phase: 'downloading', receivedBytes: 1, text: '下載中 25%' },
      { phase: 'downloading', receivedBytes: 3, text: '下載中 75%' },
      { phase: 'starting', receivedBytes: 4, text: '啟動新版本' },
    ] as const;
    for (const { phase, receivedBytes, text } of steps) {
      tellProgress({ phase, receivedBytes, totalBytes: 4 });
      expect(within(row).getByText(text)).toBeVisible();
      expect(bar).toHaveAttribute('aria-valuetext', text);
      expect(said()).toEqual([RUNNING]);
    }
    unmount();
  });

  it('says why an update failed without the time since, which goes on', async () => {
    const { row, tell, unmount } = await showRow();
    tell({ failedUpdate: failedFor('download') });
    expect(await within(row).findByText('剛剛', { selector: 'time' })).toBeVisible();
    expect(within(row).getByRole('status').textContent).toBe(
      '沒能更新到 2.3.0，仍在使用 2.2.4。下載沒有完成，可能是網路或商店暫時連不上。',
    );
    unmount();
  });
});

describe('the keyboard while an update comes and goes by itself', () => {
  it('goes from 立即更新 to 取消, and back when the update stops', async () => {
    const { button, tell, unmount } = await showRow();
    const update = await button('立即更新');
    act(() => update.focus());
    tell({ updating: true });
    expect(await button('取消')).toHaveFocus();
    tell({});
    expect(await button('立即更新')).toHaveFocus();
    unmount();
  });

  it.each<[string, Partial<InstalledPlugin>, string]>([
    ['is installed', { version: '2.3.0', update: null }, MENU],
    ['fails', { failedUpdate: failedFor('download') }, '再試一次'],
    ['fails with nothing to press', { failedUpdate: failedFor('needsNewerApp') }, MENU],
  ])('stays in the row when the update %s', async (_, since, name) => {
    const { button, tell, unmount } = await showRow();
    const update = await button('立即更新');
    act(() => update.focus());
    tell({ updating: true });
    const cancel = await button('取消');
    expect(cancel).toHaveFocus();
    tell(since);
    await waitFor(() => expect(cancel).not.toBeInTheDocument());
    expect(await button(name)).toHaveFocus();
    unmount();
  });

  it('is left alone elsewhere, and where nothing has it', async () => {
    const { button, tell, unmount } = await showRow();
    const update = await button('立即更新');
    const menu = await button(MENU);
    act(() => update.focus());
    act(() => menu.focus());
    tell({ updating: true });
    const cancel = await button('取消');
    expect(menu).toHaveFocus();

    act(() => cancel.focus());
    act(() => cancel.blur());
    tell({});
    await button('立即更新');
    expect(document.body).toHaveFocus();
    unmount();
  });

  it('is there when the window comes back from behind another', async () => {
    const { button, tell, unmount } = await showRow();
    const update = await button('立即更新');
    act(() => update.focus());
    // Going behind leaves the window's focused element as it was.
    fireEvent.blur(update);
    tell({ updating: true });
    expect(await button('取消')).toHaveFocus();
    unmount();
  });

  it('comes back to 取消 from the notes, open since before the update began', async () => {
    const { user, row, tell, unmount } = await showRow();
    await user.click(await within(row).findByRole('link', { name: '更新內容' }));
    const sheet = await screen.findByRole('dialog', { name: '「對話匯出」這次更新了什麼' });
    tell({ updating: true });
    await user.click(await within(sheet).findByRole('button', { name: '完成' }));
    await waitFor(() => expect(within(row).getByRole('button', { name: '取消' })).toHaveFocus());
    unmount();
  });
});

describe('a key pressed twice in a row', () => {
  const pass = (milliseconds: number) => act(() => vi.advanceTimersByTimeAsync(milliseconds));

  afterEach(() => {
    vi.useRealTimers();
  });

  /** The row with the keyboard on 「立即更新」, where time goes by only as `pass` says. */
  async function showOnUpdate() {
    const { row, button, unmount } = await showRow();
    const update = await button('立即更新');
    act(() => update.focus());
    vi.useFakeTimers();
    return {
      unmount,
      now: (name: string) => within(row).getByRole('button', { name }),
      isRunning: () => within(row).queryByRole('progressbar', { name: RUNNING }) !== null,
    };
  }

  /** Presses `key` on what has the keyboard; the time after it is that between two quick presses. */
  async function press(key: string) {
    const target = document.activeElement ?? document.body;
    fireEvent.keyDown(target, { key });
    fireEvent.keyUp(target, { key });
    await pass(150);
  }

  it.each([
    { name: 'Enter', key: 'Enter' },
    { name: 'the space bar', key: ' ' },
  ])('does not stop the update it began: $name', async ({ key }) => {
    const { now, isRunning, unmount } = await showOnUpdate();
    await press(key);
    expect(now('取消')).toHaveFocus();
    await press(key);
    expect(isRunning()).toBe(true);
    expect(now('取消')).toHaveFocus();
    unmount();
  });

  it('does not either where the second one is held down', async () => {
    const { now, isRunning, unmount } = await showOnUpdate();
    await press('Enter');
    const cancel = now('取消');
    fireEvent.keyDown(cancel, { key: 'Enter' });
    for (let held = 0; held < 1_000; held += 50) {
      await pass(50);
      fireEvent.keyDown(cancel, { key: 'Enter', repeat: true });
    }
    fireEvent.keyUp(cancel, { key: 'Enter' });
    await pass(150);
    expect(isRunning()).toBe(true);
    unmount();
  });

  it('counts on 取消 a moment later, and does not begin the update again then', async () => {
    const { now, isRunning, unmount } = await showOnUpdate();
    await press('Enter');
    await pass(600);
    await press('Enter');
    expect(now('立即更新')).toHaveFocus();
    await press('Enter');
    expect(isRunning()).toBe(false);
    expect(now('立即更新')).toHaveFocus();
    unmount();
  });

  it('holds up no click: one on 取消 stops the update at once', async () => {
    const { user, button, unmount } = await showRow();
    await user.click(await button('立即更新'));
    await user.click(await button('取消'));
    expect(await button('立即更新')).toBeVisible();
    unmount();
  });
});
