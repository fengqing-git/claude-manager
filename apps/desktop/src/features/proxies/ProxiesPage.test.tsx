import { act, screen, waitFor, within } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids, pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ProxiesPage } from './ProxiesPage';
import { connectionWithChainedSocks5, goThrough } from './proxyTestKit';

/** Counts the proxies the page asked to test. */
function countTests(connection: MockConnection): string[] {
  const tested: string[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (method === 'proxy.test') tested.push((params as { id: string }).id);
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  return tested;
}

async function proxyRow(name: string) {
  const target = await screen.findByRole('button', { name: new RegExp(`^${name}，`) });
  const row = target.closest('li');
  if (!row) throw new Error(`no row for ${name}`);
  return row;
}

/** Asks to delete a proxy from its row's menu. */
async function askToDelete(user: UserEvent, name: string) {
  const row = await proxyRow(name);
  await user.click(within(row).getByRole('button', { name: `「${name}」的動作` }));
  await user.click(await screen.findByRole('menuitem', { name: '刪除…' }));
}

describe('ProxiesPage', () => {
  it('lists each proxy with its address and who uses it, untested until asked', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<ProxiesPage />);
    expect(await screen.findByText('5 台')).toBeVisible();
    const taipei = await proxyRow('Taipei');
    expect(within(taipei).getByText('tpe.example.org:1080')).toBeVisible();
    expect(within(taipei).getByText('尚未測試')).toBeVisible();
    expect(within(taipei).getByRole('link', { name: 'Research' })).toHaveAttribute(
      'href',
      expect.stringContaining('/accounts/4'),
    );
    expect(within(await proxyRow('Seoul Backup')).getByText('沒有帳號使用')).toBeVisible();
    unmount();
  });

  it('names each proxy’s protocol, and how a link proxy connects', async () => {
    const { unmount } = renderWithProviders(<ProxiesPage />);
    const singapore = await proxyRow('Singapore');
    expect(within(singapore).getByText('VLESS')).toBeVisible();
    expect(within(singapore).getByText('sg.example.net:443')).toBeVisible();
    expect(within(singapore).getByText('REALITY · Vision')).toBeVisible();
    const osaka = await proxyRow('Osaka Home');
    expect(within(osaka).getByText('Hysteria 2')).toBeVisible();
    expect(within(osaka).getByText('osaka-home.example.org:8443')).toBeVisible();
    const tokyo = await proxyRow('Tokyo 1');
    expect(within(tokyo).getByText('SOCKS5')).toBeVisible();
    expect(within(tokyo).getByText('tokyo1.example.net:1080')).toBeVisible();
    unmount();
  });

  it('shows a SOCKS5 server behind a front node as the link proxy it is', async () => {
    pretendPlatform('mac');
    const { connection } = await connectionWithChainedSocks5();
    const { user, unmount } = renderWithProviders(<ProxiesPage />, { connection });
    const row = await proxyRow('Static IP');
    expect(within(row).getByText('SOCKS5')).toBeVisible();
    expect(within(row).getByText('203.0.113.50:1080')).toBeVisible();
    expect(within(row).getByText('經前置節點')).toBeVisible();

    await user.click(within(row).getByRole('button', { name: '「Static IP」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '刪除…' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '刪除代理伺服器「Static IP」？',
    });
    expect(within(dialog).getByText('鑰匙圈裡的連結會一起刪除。')).toBeVisible();
    unmount();
  });

  it('tests every proxy at once and explains the one that fails, with a fix', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const tested = countTests(connection);
    const { user, unmount } = renderWithProviders(<ProxiesPage />, { connection });
    const testAll = await screen.findByRole('button', { name: '全部測試' });
    await user.click(testAll);
    await waitFor(() => expect(tested).toHaveLength(5));

    const tokyo = await proxyRow('Tokyo 1');
    expect(await within(tokyo).findByText('日本', {}, { timeout: 3000 })).toBeVisible();
    expect(within(tokyo).getByText(/^203\.0\.113\.7 · /)).toBeVisible();

    const seoul = await proxyRow('Seoul Backup');
    expect(await within(seoul).findByText('無法連線')).toBeVisible();
    expect(within(seoul).getByText('無法連上代理伺服器「Seoul Backup」')).toBeVisible();
    await waitFor(() => expect(testAll).toBeEnabled());

    await user.click(within(seoul).getByRole('button', { name: '編輯…' }));
    expect(await screen.findByRole('dialog', { name: '編輯「Seoul Backup」' })).toBeVisible();
    unmount();
  });

  it('keeps editing and deleting in the row’s menu, and on right-click', async () => {
    const { user, unmount } = renderWithProviders(<ProxiesPage />);
    const osaka = await proxyRow('Osaka Home');
    await user.click(within(osaka).getByRole('button', { name: '「Osaka Home」的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '刪除…' }));
    const dialog = await screen.findByRole('alertdialog', {
      name: '代理伺服器「Osaka Home」還在使用中',
    });
    expect(within(dialog).getByRole('link', { name: '替 Personal 更換' })).toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: '完成' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());

    await user.pointer({ keys: '[MouseRight]', target: await proxyRow('Taipei') });
    await user.click(await screen.findByRole('menuitem', { name: '編輯…' }));
    expect(await screen.findByRole('dialog', { name: '編輯「Taipei」' })).toBeVisible();
    unmount();
  });
});

describe('proxies that go through others', () => {
  it('names the one each goes through, and what an otherwise unused one is for', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await goThrough(connection, ids.tokyo, ids.osaka);
    await goThrough(connection, ids.taipei, ids.tokyo);
    const { unmount } = renderWithProviders(<ProxiesPage />, { connection });
    const taipei = await proxyRow('Taipei');
    expect(within(taipei).getByText('tpe.example.org:1080')).toBeVisible();
    // The nearest one only: Tokyo 1 has a row that says what it goes through itself.
    expect(within(taipei).getByText('經過 Tokyo 1')).toBeVisible();
    const tokyo = await proxyRow('Tokyo 1');
    expect(within(tokyo).getByText('經過 Osaka Home')).toBeVisible();
    expect(within(tokyo).getByText('Taipei 經過它')).toBeVisible();
    // Its accounts matter more than the proxies that go through it.
    const osaka = await proxyRow('Osaka Home');
    expect(within(osaka).getByRole('link', { name: 'Personal' })).toBeVisible();
    expect(within(osaka).queryByText(/經過/)).not.toBeInTheDocument();
    expect(within(await proxyRow('Seoul Backup')).getByText('沒有帳號使用')).toBeVisible();
    unmount();
  });

  it('counts the proxies behind one when their names would not fit', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await goThrough(connection, ids.taipei, ids.tokyo);
    await goThrough(connection, ids.seoul, ids.tokyo);
    const { unmount } = renderWithProviders(<ProxiesPage />, { connection });
    const tokyo = await proxyRow('Tokyo 1');
    expect(within(tokyo).getByText('Taipei、Seoul Backup 經過它')).toBeVisible();
    await act(() => goThrough(connection, ids.singapore, ids.tokyo));
    expect(await within(tokyo).findByText('3 台代理經過它')).toBeVisible();
    unmount();
  });

  it('keeps both ways apart for a proxy pasted with a front node of its own', async () => {
    const { connection, proxy } = await connectionWithChainedSocks5();
    await goThrough(connection, proxy.id, ids.tokyo);
    const { unmount } = renderWithProviders(<ProxiesPage />, { connection });
    const row = await proxyRow('Static IP');
    expect(within(row).getByText('經過 Tokyo 1')).toBeVisible();
    expect(within(row).getByText('經前置節點')).toBeVisible();
    unmount();
  });

  it('offers to edit the one on the way when that is what fails', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await goThrough(connection, ids.taipei, ids.seoul);
    const { user, unmount } = renderWithProviders(<ProxiesPage />, { connection });
    const taipei = await proxyRow('Taipei');
    await user.click(within(taipei).getByRole('button', { name: '測試「Taipei」' }));
    const problem = '前置代理「Seoul Backup」連不上';
    expect(await within(taipei).findByText(problem, {}, { timeout: 3000 })).toBeVisible();
    await user.click(within(taipei).getByRole('button', { name: '編輯「Seoul Backup」…' }));
    expect(await screen.findByRole('dialog', { name: '編輯「Seoul Backup」' })).toBeVisible();
    unmount();
  });

  it('deletes one only after the proxies that go through it go another way', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await goThrough(connection, ids.taipei, ids.tokyo);
    const { user, unmount } = renderWithProviders(<ProxiesPage />, { connection });
    await askToDelete(user, 'Tokyo 1');
    const inUse = await screen.findByRole('alertdialog', {
      name: '代理伺服器「Tokyo 1」還在使用中',
    });
    expect(within(inUse).getByText('先改掉這些代理伺服器的「先經過」，再刪除。')).toBeVisible();
    await user.click(within(inUse).getByRole('link', { name: '修改「Taipei」' }));
    const editor = await screen.findByRole('dialog', { name: '編輯「Taipei」' });
    await act(async () => {
      await connection.client.call('proxy.update', { id: ids.taipei, front: 'clear' });
    });
    await user.click(within(editor).getByRole('button', { name: '取消' }));

    const confirm = await screen.findByRole('alertdialog', {
      name: '刪除代理伺服器「Tokyo 1」？',
    });
    await user.click(within(confirm).getByRole('button', { name: '刪除' }));
    await waitFor(async () => {
      const proxies = await connection.client.call('proxy.list', null);
      expect(proxies.map((proxy) => proxy.name)).not.toContain('Tokyo 1');
    });
    unmount();
  });

  it('lists the accounts and the proxies that keep one from being deleted', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await goThrough(connection, ids.taipei, ids.osaka);
    const { user, unmount } = renderWithProviders(<ProxiesPage />, { connection });
    await askToDelete(user, 'Osaka Home');
    const dialog = await screen.findByRole('alertdialog', {
      name: '代理伺服器「Osaka Home」還在使用中',
    });
    expect(within(dialog).getByText('先讓這些帳號和代理伺服器不再使用它，再刪除。')).toBeVisible();
    expect(within(dialog).getByRole('link', { name: '替 Personal 更換' })).toBeVisible();
    expect(within(dialog).getByRole('link', { name: '修改「Taipei」' })).toBeVisible();
    unmount();
  });
});
