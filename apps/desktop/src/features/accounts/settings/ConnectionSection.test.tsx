import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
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

  it('keeps Linux and the account browser off the LAN until asked, then lets them reach it at once', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<Section />, { connection });
    const lan = await screen.findByRole('switch', { name: '允許沙箱與帳號瀏覽器連到區網' });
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
