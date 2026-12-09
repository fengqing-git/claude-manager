import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SignOutDialog } from './SignOutDialog';

function setup(prepare?: (connection: ReturnType<typeof createMockConnection>) => void) {
  const connection = createMockConnection({ live: false, latency: 0 });
  prepare?.(connection);
  const onOpenChange = vi.fn();
  const rendered = renderWithProviders(<SignOutDialog isOpen onOpenChange={onOpenChange} />, {
    connection,
  });
  return { ...rendered, onOpenChange };
}

describe('SignOutDialog', () => {
  it('says that signing out unpairs every phone, and makes 登出 red', async () => {
    const { user, connection, onOpenChange, unmount } = setup((mock) => {
      mock.scenarios.phoneRemote('connected');
      // No account running, so only the phones make signing out destructive.
      void mock.client.call('instance.stopAll', { force: true });
    });
    const dialog = await screen.findByRole('alertdialog', { name: '要登出嗎？' });
    expect(
      await within(dialog).findByText('這台電腦配對的 2 支手機也會一起登出。'),
    ).toBeInTheDocument();
    await waitFor(() => expect(within(dialog).queryByText(/個帳號.*正在執行/)).toBeNull());
    const confirm = within(dialog).getByRole('button', { name: '登出' });
    expect(confirm).toHaveAttribute('data-variant', 'destructive');
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();

    await user.click(confirm);
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect((await connection.client.call('remote.status', null)).phones).toEqual([]);
    unmount();
  });

  it('leaves phones out when none are paired, or the background service has no such feature', async () => {
    const first = setup((mock) => {
      void mock.client.call('instance.stopAll', { force: true });
    });
    const dialog = await screen.findByRole('alertdialog', { name: '要登出嗎？' });
    await waitFor(() =>
      expect(within(dialog).getByRole('button', { name: '登出' })).toHaveAttribute(
        'data-variant',
        'primary',
      ),
    );
    expect(within(dialog).queryByText(/支手機/)).toBeNull();
    first.unmount();

    const second = setup((mock) => {
      const original = mock.client.call.bind(mock.client);
      vi.spyOn(mock.client, 'call').mockImplementation(((method, params) =>
        method === 'remote.status'
          ? Promise.reject(new DaemonError({ code: 'invalid_request', message: 'unknown method' }))
          : original(method, params)) as typeof mock.client.call);
    });
    const again = await screen.findByRole('alertdialog', { name: '要登出嗎？' });
    expect(await within(again).findByText(/個帳號.*正在執行/)).toBeInTheDocument();
    expect(within(again).queryByText(/支手機/)).toBeNull();
    second.unmount();
  });
});
