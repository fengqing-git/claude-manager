import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { goThrough } from '@/features/proxies/proxyTestKit';
import { createMockConnection } from '@/ipc/mock';
import { useInstanceById } from '@/ipc/queries';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountSettingsSheet } from '../AccountSettingsSheet';
import { ConnectionSection } from './ConnectionSection';

function Section() {
  const view = useInstanceById(ids.research);
  return view ? <ConnectionSection view={view} /> : null;
}

describe('the account’s connection settings', () => {
  it('switches the account to a proxy added from its proxy menu', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    const proxy = await screen.findByRole('button', { name: /代理伺服器$/ });
    await user.click(proxy);
    await user.click(await screen.findByRole('option', { name: '新增代理伺服器…' }));
    const editor = await screen.findByRole('dialog');
    await user.type(within(editor).getByRole('textbox', { name: '名稱' }), 'Lisbon');
    await user.type(within(editor).getByRole('textbox', { name: '位址' }), '198.51.100.9');
    await user.click(within(editor).getByRole('button', { name: '新增' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await waitFor(() => expect(proxy).toHaveTextContent('Lisbon'));
    const proxies = await connection.client.call('proxy.list', null);
    const lisbon = proxies.find((candidate) => candidate.name === 'Lisbon');
    const research = await connection.client.call('instance.get', { instance: ids.research });
    expect(research.instance.proxyId).toBe(lisbon?.id);
    unmount();
    connection.dispose();
  });

  it('writes out the proxies gone through first, once there are any', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { unmount } = renderWithProviders(<Section />, { connection });
    const proxy = await screen.findByRole('button', { name: /代理伺服器$/ });
    await waitFor(() => expect(proxy).toHaveTextContent('Taipei'));
    expect(screen.queryByText('先經過')).not.toBeInTheDocument();

    await act(() => goThrough(connection, ids.taipei, ids.tokyo));
    const row = (await screen.findByText('先經過')).closest('[data-layout]');
    expect(row).toHaveTextContent(/^先經過Tokyo 1$/);
    await act(() => goThrough(connection, ids.tokyo, ids.osaka));
    await waitFor(() => expect(row).toHaveTextContent('Osaka Home → Tokyo 1'));
    unmount();
  });

  it('keeps Linux off the LAN until asked, then lets it reach the LAN at once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    const lan = await screen.findByRole('switch', { name: '允許沙箱連到區網' });
    expect(lan).not.toBeChecked();
    expect(lan).toHaveAccessibleDescription(expect.stringContaining('請只對信任的帳號開啟'));
    lan.focus();
    await user.keyboard(' ');

    await waitFor(() => expect(lan).toBeChecked());
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.research,
      patch: { lanAccess: true },
    });
    const research = await connection.client.call('instance.get', { instance: ids.research });
    expect(research.instance.lanAccess).toBe(true);
    unmount();
    connection.dispose();
  });

  it('turns following on and off with the background service, which keeps it', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    function Personal() {
      const view = useInstanceById(ids.personal);
      return view ? <ConnectionSection view={view} /> : null;
    }
    const { user, unmount } = renderWithProviders(<Personal />, { connection });
    const follow = await screen.findByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    expect(follow).not.toBeChecked();
    expect(screen.getByText('目前：Asia/Tokyo · 中文（台灣）')).toBeVisible();

    follow.focus();
    await user.keyboard(' ');
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.personal,
      patch: { followProxyRegion: true },
    });
    await waitFor(() => expect(follow).toBeChecked());
    // Until its proxy has told where it comes out, the old time zone stands for nothing.
    expect(await screen.findByText('時區等代理連上後再定，用它出口所在地的')).toBeVisible();
    expect(
      await screen.findByText('目前：Asia/Tokyo · 日文（日本）', undefined, { timeout: 3000 }),
    ).toBeVisible();

    await user.keyboard(' ');
    expect(call).toHaveBeenCalledWith('instance.update', {
      id: ids.personal,
      patch: { followProxyRegion: false, timezone: 'Asia/Tokyo' },
    });
    await waitFor(() => expect(follow).not.toBeChecked());
    unmount();
    connection.dispose();
  }, 20_000);

  it('stops an account from an older version at the time zone shown, not its former one', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const { client } = connection;
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    // Nobody said whether it follows: the background service went by the new proxy.
    await act(() =>
      client.call('instance.update', { id: ids.research, patch: { proxyId: ids.tokyo } }),
    );
    const shown = '目前：Asia/Tokyo · 中文（台灣）';
    expect(await screen.findByText(shown, undefined, { timeout: 3000 })).toBeVisible();
    const follow = screen.getByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    expect(follow).toBeChecked();
    follow.focus();
    await user.keyboard(' ');

    await waitFor(() => expect(follow).not.toBeChecked());
    expect(screen.getByText(shown)).toBeVisible();
    const { instance } = await client.call('instance.get', { instance: ids.research });
    expect(instance).toMatchObject({
      followProxyRegion: false,
      environment: { timezone: 'Asia/Tokyo' },
    });
    unmount();
    connection.dispose();
  }, 20_000);

  it('has whoever stops following before the proxy told anything choose the time zone', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.research}
        initialSection="connection"
      />,
      { connection },
    );
    // From an older version that never said: the background service follows for it.
    const follow = await screen.findByRole('switch', { name: '時區與語言跟隨代理伺服器' });
    expect(follow).toBeChecked();
    follow.focus();
    await user.keyboard(' ');

    expect(await screen.findByRole('tabpanel', { name: '沙箱' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('combobox', { name: '時區' })).toHaveFocus());
    expect(call).not.toHaveBeenCalledWith('instance.update', expect.anything());
    unmount();
    connection.dispose();
  }, 20_000);

  it('sends connections from the LAN into Linux to the service ports', async () => {
    const { user, unmount } = renderWithProviders(
      <AccountSettingsSheet
        isOpen
        onOpenChange={vi.fn()}
        instanceId={ids.research}
        initialSection="connection"
      />,
    );
    const panel = await screen.findByRole('tabpanel', { name: '連線' });
    within(panel).getByRole('link', { name: '服務連接埠' }).focus();
    await user.keyboard('{Enter}');

    const ports = screen.getByRole('tab', { name: '服務連接埠' });
    expect(ports).toHaveAttribute('aria-selected', 'true');
    expect(ports).toHaveFocus();
    expect(await screen.findByRole('tabpanel', { name: '服務連接埠' })).toBeInTheDocument();
    unmount();
  });
});
