import { screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { BrowserLocalServicesSection } from './BrowserLocalServicesSection';

async function fixture() {
  const connection = createMockConnection({ live: false, latency: 0, browserTestMode: true });
  const accounts = await connection.client.call('instance.list', null);
  const view = accounts.find((candidate) => candidate.status.state.kind === 'running');
  const other = accounts.find((candidate) => candidate.instance.id !== view?.instance.id);
  if (!view || !other) throw new Error('missing test accounts');
  return { connection, view, other };
}

describe('account browser local websites', () => {
  it('refuses another account’s response and reports unknown permissions without an empty claim', async () => {
    const { connection, view, other } = await fixture();
    const foreign = await connection.client.call('browser.localServices.set', {
      instance: other.instance.id,
      target: 'host',
      port: 9000,
      enabled: true,
    });
    const native = connection.client.call.bind(connection.client);
    connection.client.call = ((method, params) => {
      if (method === 'browser.localServices.list') return Promise.resolve([foreign]);
      return native(method, params);
    }) as typeof connection.client.call;
    const { unmount } = renderWithProviders(<BrowserLocalServicesSection view={view} />, {
      connection,
    });
    await screen.findByText('無法取得本機網站設定');
    expect(screen.queryByText('http://host.cm.localhost:9000')).not.toBeInTheDocument();
    expect(screen.queryByText('尚未允許任何連接埠')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新增本機網站' })).toBeDisabled();
    unmount();
  });

  it('opens a host rule as soon as it is allowed', async () => {
    const { connection, view } = await fixture();
    await connection.client.call('browser.localServices.set', {
      instance: view.instance.id,
      target: 'host',
      port: 9000,
      enabled: true,
    });
    const { unmount } = renderWithProviders(<BrowserLocalServicesSection view={view} />, {
      connection,
    });
    await screen.findByText('http://host.cm.localhost:9000');
    expect(screen.getByText('已允許此帳號存取')).toBeVisible();
    expect(screen.queryByText(/控制這台電腦/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '開啟網站' })).toBeEnabled();
    unmount();
  });

  it('keeps permissions empty until the user allows one exact location and port', async () => {
    const { connection, view } = await fixture();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<BrowserLocalServicesSection view={view} />, {
      connection,
    });
    await screen.findAllByText('尚未允許任何連接埠');
    expect(call.mock.calls.some(([method]) => method === 'browser.localServices.set')).toBe(false);
    await user.click(screen.getByRole('button', { name: '新增本機網站' }));
    expect(screen.getByRole('button', { name: /網站執行位置/ })).toHaveTextContent(
      '這個帳號的沙箱',
    );
    await user.click(screen.getByRole('button', { name: '允許存取' }));
    await screen.findByText('http://localhost:3000');
    expect(call).toHaveBeenCalledWith('browser.localServices.set', {
      instance: view.instance.id,
      target: 'guest',
      port: 3000,
      enabled: true,
    });
    await user.click(screen.getByRole('button', { name: '開啟網站' }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('browser.open', {
        instance: view.instance.id,
        url: 'http://localhost:3000',
      }),
    );
    expect(
      call.mock.calls.some(([method]) => method === 'instance.start' || method.startsWith('port.')),
    ).toBe(false);
    unmount();
  });

  it('allows the same port separately for Linux and this computer and removes only its target', async () => {
    const { connection, view } = await fixture();
    await connection.client.call('browser.localServices.set', {
      instance: view.instance.id,
      target: 'guest',
      port: 3000,
      enabled: true,
    });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<BrowserLocalServicesSection view={view} />, {
      connection,
    });
    await user.click(await screen.findByRole('button', { name: '新增本機網站' }));
    expect(screen.getByRole('button', { name: '允許存取' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: /網站執行位置/ }));
    await user.click(await screen.findByRole('option', { name: '這台電腦' }));
    await user.click(screen.getByRole('button', { name: '允許存取' }));
    await screen.findByText('http://host.cm.localhost:3000');
    expect(call).toHaveBeenCalledWith('browser.localServices.set', {
      instance: view.instance.id,
      target: 'host',
      port: 3000,
      enabled: true,
    });
    await user.click(screen.getByRole('button', { name: 'http://host.cm.localhost:3000 的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除' }));
    await waitFor(() =>
      expect(screen.queryByText('http://host.cm.localhost:3000')).not.toBeInTheDocument(),
    );
    expect(screen.getByText('http://localhost:3000')).toBeVisible();
    expect(call).toHaveBeenCalledWith('browser.localServices.remove', {
      instance: view.instance.id,
      target: 'host',
      port: 3000,
    });
    unmount();
  });

  it('keeps an allowed switch selected until revocation is acknowledged and preserves failure', async () => {
    const { connection, view } = await fixture();
    await connection.client.call('browser.localServices.set', {
      instance: view.instance.id,
      target: 'guest',
      port: 3000,
      enabled: true,
    });
    const native = connection.client.call.bind(connection.client);
    let rejectChange: ((reason: unknown) => void) | undefined;
    connection.client.call = ((method, params) => {
      if (method === 'browser.localServices.set') {
        return new Promise((_resolve, reject) => {
          rejectChange = reject;
        });
      }
      return native(method, params);
    }) as typeof connection.client.call;
    const { user, unmount } = renderWithProviders(<BrowserLocalServicesSection view={view} />, {
      connection,
    });
    const control = await screen.findByRole('switch', {
      name: '允許存取 http://localhost:3000',
    });
    await user.click(control);
    expect(control).toBeChecked();
    expect(control).toBeDisabled();
    rejectChange?.(new DaemonError(apiError('invalid_request', 'fixture revocation rejected')));
    await waitFor(() => expect(control).toBeEnabled());
    expect(control).toBeChecked();
    expect(screen.getByRole('button', { name: '詳細資訊' })).toBeVisible();
    unmount();
  });

  it('changes accounts without reusing another account’s cached permissions', async () => {
    const { connection, view, other } = await fixture();
    await connection.client.call('browser.localServices.set', {
      instance: view.instance.id,
      target: 'guest',
      port: 3000,
      enabled: true,
    });
    await connection.client.call('browser.localServices.set', {
      instance: other.instance.id,
      target: 'host',
      port: 9000,
      enabled: false,
    });
    function Accounts() {
      const [current, setCurrent] = useState(view);
      return (
        <>
          <button type="button" onClick={() => setCurrent(other)}>
            Switch test account
          </button>
          <BrowserLocalServicesSection key={current.instance.id} view={current} />
        </>
      );
    }
    const { user, unmount } = renderWithProviders(<Accounts />, { connection });
    await screen.findByText('http://localhost:3000');
    await user.click(screen.getByRole('button', { name: 'Switch test account' }));
    await screen.findByText('http://host.cm.localhost:9000');
    expect(screen.queryByText('http://localhost:3000')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '開啟網站' })).toBeDisabled();
    unmount();
  });
});
