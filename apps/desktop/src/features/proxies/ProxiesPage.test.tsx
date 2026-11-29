import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ProxiesPage } from './ProxiesPage';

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
