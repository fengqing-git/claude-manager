import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { AccountRow } from '@/features/accounts/AccountRow';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NetworkCutBanner } from './NetworkCutBanner';

async function cutOff() {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.cutNetwork(2);
  const views = await connection.client.call('instance.list', null);
  const personal = views.find((view) => view.instance.slot === 2);
  if (!personal) throw new Error('no Personal');
  return { connection, personal };
}

describe('an account whose network is paused', () => {
  it('says why in the workspace and offers to save its proxy again', async () => {
    const { connection, personal } = await cutOff();
    const { user, unmount } = renderWithProviders(<NetworkCutBanner view={personal} />, {
      connection,
    });
    const banner = await screen.findByRole('status');
    expect(within(banner).getByText(/Personal 的網路已暫停，以免連線繞過代理伺服器/)).toBeVisible();
    expect(within(banner).getByText(/鑰匙圈存取遭到拒絕/)).toBeVisible();
    await user.click(await within(banner).findByRole('button', { name: '編輯代理伺服器' }));
    expect(await screen.findByRole('dialog')).toBeVisible();

    // Saving the proxy again brings the account back online.
    if (!personal.instance.proxyId) throw new Error('Personal has no proxy');
    await connection.client.call('proxy.update', { id: personal.instance.proxyId });
    await waitFor(async () => {
      const views = await connection.client.call('instance.list', null);
      expect(views.find((view) => view.instance.slot === 2)?.status.lastError).toBeNull();
    });
    unmount();
  });

  it('says so in the overview, in the status line and above the fix', async () => {
    const { connection, personal } = await cutOff();
    const { unmount } = renderWithProviders(<AccountRow view={personal} />, { connection });
    expect(await screen.findByText('Personal 的網路已暫停，以免連線繞過代理伺服器')).toBeVisible();
    expect(screen.getAllByText(/網路已暫停/).length).toBeGreaterThan(1);
    unmount();
  });
});

describe('a proxy that is still in use', () => {
  it('offers to switch the first account using it to another proxy', async () => {
    const { user, unmount } = renderWithProviders(
      <ErrorNotice
        error={{
          code: 'proxy_in_use',
          message: 'in use',
          params: { proxy: 'Taipei', accounts: 'claude4, claude2' },
        }}
      />,
    );
    await user.click(await screen.findByRole('button', { name: '選擇代理伺服器' }));
    expect(await screen.findByRole('dialog')).toBeVisible();
    unmount();
  });
});
