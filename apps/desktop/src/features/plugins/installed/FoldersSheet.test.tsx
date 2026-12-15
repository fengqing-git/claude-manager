import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { HOME } from '@/ipc/mock/fixtures';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type { InstalledPlugins as InstalledList } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { InstalledPlugins } from './InstalledPlugins';

type User = ReturnType<typeof renderWithProviders>['user'];

const SNIPPETS = '提示詞片語庫';

/** A mock daemon whose `plugin.list` answers are changed by `edit` first. */
function connectionWithList(edit: (list: InstalledList) => InstalledList = (list) => list) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    const answer = await call(method as never, params as never);
    return method === 'plugin.list' ? edit(answer as InstalledList) : answer;
  }) as typeof connection.client.call;
  return connection;
}

async function pluginRow(name: string) {
  const title = await screen.findByText(name, { selector: 'span[title]' });
  const row = title.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

async function openMenu(user: User, name: string) {
  const row = await pluginRow(name);
  await user.click(within(row).getByRole('button', { name: `「${name}」的動作` }));
}

async function openFolders(user: User, name: string) {
  await openMenu(user, name);
  await user.click(await screen.findByRole('menuitem', { name: '管理資料夾…' }));
  return screen.findByRole('dialog', { name: `「${name}」可以讀取的資料夾` });
}

function setFoldersCalls(spy: { mock: { calls: ReadonlyArray<ReadonlyArray<unknown>> } }) {
  return spy.mock.calls
    .filter(([method]) => method === 'plugin.setFolders')
    .map(([, params]) => params);
}

describe('FoldersSheet', () => {
  it('is offered only for a plugin that opens conversations', async () => {
    const { user, unmount } = renderWithProviders(<InstalledPlugins />);
    await openMenu(user, '代理健康檢查');
    expect(await screen.findByRole('menuitem', { name: '查看記錄' })).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: '管理資料夾…' })).toBeNull();
    unmount();
  });

  it('picks the folders shared with its accounts that its conversations may read', async () => {
    const connection = connectionWithList();
    const spy = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const sheet = await openFolders(user, SNIPPETS);
    const list = within(sheet).getByRole('list', { name: '資料夾' });
    const boxes = within(list).getAllByRole('checkbox');
    expect(boxes.map((box) => box.getAttribute('aria-label'))).toEqual([
      '~/Developer/app',
      '~/Developer/legacy-api，已變更',
      '~/Developer/website',
      '~/Research/papers',
      '/Volumes/Archive/old-site，磁碟未連接',
    ]);
    expect(boxes.filter((box) => (box as HTMLInputElement).checked)).toHaveLength(2);
    const save = within(sheet).getByRole('button', { name: '儲存' });
    expect(save).toBeDisabled();

    await user.click(within(list).getByRole('checkbox', { name: '~/Developer/app' }));
    await user.click(within(list).getByRole('checkbox', { name: '~/Developer/website' }));
    expect(within(sheet).getByText('不勾選資料夾，它就無法開啟對話。')).toBeInTheDocument();
    await user.click(within(list).getByRole('checkbox', { name: '~/Research/papers' }));
    expect(within(sheet).queryByText('不勾選資料夾，它就無法開啟對話。')).toBeNull();
    await user.click(save);
    expect(setFoldersCalls(spy)).toEqual([
      { plugin: pluginIdOf('prompt-snippets'), folders: [`${HOME}/Research/papers`] },
    ]);

    const again = await openFolders(user, SNIPPETS);
    expect(within(again).getByRole('checkbox', { name: '~/Research/papers' })).toBeChecked();
    expect(within(again).getByRole('checkbox', { name: '~/Developer/app' })).not.toBeChecked();
    unmount();
  });

  it('shows a folder it can no longer use, which can only be taken off', async () => {
    const gone = `${HOME}/Gone`;
    const notes = `${HOME}/Documents/notes`;
    const connection = connectionWithList((list) => ({
      ...list,
      plugins: list.plugins.map((plugin) =>
        plugin.slug === 'prompt-snippets'
          ? { ...plugin, folders: [`${HOME}/Developer/app`, gone, notes] }
          : plugin,
      ),
    }));
    const spy = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<InstalledPlugins />, { connection });
    const sheet = await openFolders(user, SNIPPETS);
    const list = within(sheet).getByRole('list', { name: '資料夾' });
    const lost = within(list).getByRole('checkbox', { name: '~/Gone，已停止共用' });
    const elsewhere = within(list).getByRole('checkbox', {
      name: '~/Documents/notes，沒有與它的帳號共用',
    });
    const [first, second] = within(list).getAllByRole('checkbox');
    expect(first).toBe(elsewhere);
    expect(second).toBe(lost);
    expect(lost).toBeChecked();
    expect(lost).toBeEnabled();
    await user.click(lost);
    expect(lost).not.toBeChecked();
    expect(lost).toBeDisabled();
    await user.click(within(sheet).getByRole('button', { name: '儲存' }));
    expect(setFoldersCalls(spy)).toEqual([
      { plugin: pluginIdOf('prompt-snippets'), folders: [notes, `${HOME}/Developer/app`] },
    ]);
    unmount();
  });
});
