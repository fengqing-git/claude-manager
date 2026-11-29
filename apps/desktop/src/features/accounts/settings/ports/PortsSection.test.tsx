import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PortsSection } from './PortsSection';

async function fixture() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const accounts = await connection.client.call('instance.list', null);
  const view = accounts[0];
  const other = accounts[1];
  if (!view || !other) throw new Error('missing test accounts');
  return { connection, view, other };
}

describe('service port settings', () => {
  it('creates a localhost rule for this account without starting its VM', async () => {
    const { connection, view } = await fixture();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<PortsSection view={view} />, { connection });
    await user.click(await screen.findByRole('button', { name: '新增服務連接埠' }));
    expect(screen.getByRole('button', { name: /開放範圍/ })).toHaveTextContent('僅本機');
    await user.click(screen.getByRole('button', { name: '新增規則' }));
    await screen.findByText('127.0.0.1:3000');
    expect(call).toHaveBeenCalledWith('port.add', {
      instance: view.instance.id,
      bindAddress: '127.0.0.1',
      hostPort: 3000,
      guestPort: 3000,
      enabled: true,
    });
    expect(call.mock.calls.some(([method]) => method === 'instance.start')).toBe(false);
    unmount();
  });

  it('offers assigned LAN IPs explicitly and saves the selected exact address', async () => {
    const { connection, view } = await fixture();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<PortsSection view={view} />, { connection });
    await user.click(await screen.findByRole('button', { name: '新增服務連接埠' }));
    await user.click(screen.getByRole('button', { name: /開放範圍/ }));
    await user.click(await screen.findByRole('option', { name: /192.168.1.20/ }));
    expect(screen.getByText(/區網內其他電腦都能連入/)).toBeVisible();
    await user.click(screen.getByRole('button', { name: '新增規則' }));
    await screen.findByText('192.168.1.20:3000');
    expect(call).toHaveBeenCalledWith(
      'port.add',
      expect.objectContaining({ bindAddress: '192.168.1.20' }),
    );
    unmount();
  });

  it('shows only the current account rules and allows disabling and removing them', async () => {
    const { connection, view, other } = await fixture();
    await connection.client.call('port.add', {
      instance: view.instance.id,
      bindAddress: '127.0.0.1',
      hostPort: 3100,
      guestPort: 3000,
      enabled: true,
    });
    await connection.client.call('port.add', {
      instance: other.instance.id,
      bindAddress: '127.0.0.1',
      hostPort: 3101,
      guestPort: 3000,
      enabled: true,
    });
    const { user, unmount } = renderWithProviders(<PortsSection view={view} />, { connection });
    await screen.findByText('127.0.0.1:3100');
    expect(screen.queryByText('127.0.0.1:3101')).not.toBeInTheDocument();
    await user.click(screen.getByRole('switch', { name: '啟用本機連接埠 3100' }));
    await screen.findByText('已停用');
    await user.click(screen.getByRole('button', { name: '本機連接埠 3100 的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除' }));
    await waitFor(() => expect(screen.queryByText('127.0.0.1:3100')).not.toBeInTheDocument());
    expect((await connection.client.call('port.list', null)).map((rule) => rule.hostPort)).toEqual([
      3101,
    ]);
    unmount();
  });

  it('edits a rule from its menu and keeps its enabled state', async () => {
    const { connection, view } = await fixture();
    await connection.client.call('port.add', {
      instance: view.instance.id,
      bindAddress: '127.0.0.1',
      hostPort: 3200,
      guestPort: 3000,
      enabled: true,
    });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<PortsSection view={view} />, { connection });
    await user.click(await screen.findByRole('button', { name: '本機連接埠 3200 的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '編輯…' }));
    expect(await screen.findByRole('region', { name: '編輯服務連接埠' })).toBeVisible();
    const guest = screen.getByRole('textbox', { name: '沙箱連接埠' });
    expect(guest).toHaveValue('3000');
    await user.clear(guest);
    await user.type(guest, '8080');
    await user.click(screen.getByRole('button', { name: '儲存變更' }));
    await screen.findByText('沙箱 :8080');
    expect(call).toHaveBeenCalledWith(
      'port.update',
      expect.objectContaining({ hostPort: 3200, guestPort: 8080, enabled: true }),
    );
    unmount();
  });

  it('keeps the draft visible when saving fails', async () => {
    const { connection, view } = await fixture();
    const native = connection.client.call.bind(connection.client);
    connection.client.call = ((method, params) => {
      if (method === 'port.add')
        return Promise.reject(new DaemonError(apiError('invalid_request', 'port conflict')));
      return native(method, params);
    }) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<PortsSection view={view} />, { connection });
    await user.click(await screen.findByRole('button', { name: '新增服務連接埠' }));
    await user.click(screen.getByRole('button', { name: '新增規則' }));
    await waitFor(() => expect(screen.getByRole('button', { name: '新增規則' })).toBeEnabled());
    expect(screen.getByRole('textbox', { name: '沙箱連接埠' })).toHaveValue('3000');
    expect(await connection.client.call('port.list', null)).toEqual([]);
    unmount();
  });
});
