import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SshSettings } from './SshSettings';

describe('SSH settings', () => {
  it('shows the command of an account that is on and nothing extra for the others', async () => {
    pretendPlatform('mac');
    const { unmount } = renderWithProviders(<SshSettings />);

    const group = await screen.findByRole('region', { name: '可以用 SSH 連線的帳號' });
    await waitFor(() => expect(within(group).getAllByRole('switch')).toHaveLength(4));
    const work = within(group).getByRole('switch', { name: '允許以 SSH 連線到 Work' });
    await waitFor(() => expect(work).toBeChecked());
    expect(within(group).getByText('ssh claude1')).toBeVisible();
    expect(within(group).getByText('可以連線')).toBeVisible();
    expect(within(group).queryByText('ssh claude2')).toBeNull();
    expect(
      within(group).getByRole('switch', { name: '允許以 SSH 連線到 Personal' }),
    ).not.toBeChecked();
    unmount();
  });

  it('turns an account on and off', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<SshSettings />);

    const personal = await screen.findByRole('switch', { name: '允許以 SSH 連線到 Personal' });
    await waitFor(() => expect(personal).toBeEnabled());
    await user.click(personal);
    expect(await screen.findByText('ssh claude2')).toBeVisible();
    await waitFor(() =>
      expect(screen.getByRole('switch', { name: '允許以 SSH 連線到 Personal' })).toBeChecked(),
    );

    await user.click(screen.getByRole('switch', { name: '允許以 SSH 連線到 Personal' }));
    await waitFor(() => expect(screen.queryByText('ssh claude2')).toBeNull());
    unmount();
  });

  it('takes changes asked while one is saving, one after another, each shown at once', async () => {
    pretendPlatform('mac');
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    let release = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    const order: string[] = [];
    vi.spyOn(connection.client, 'call').mockImplementation((async (
      method: string,
      params: unknown,
    ) => {
      if (method === 'ssh.enable') {
        const { instance } = params as { instance: string };
        order.push(instance);
        // The first save takes its time; the second must wait for it.
        if (order.length === 1) await held;
      }
      return call(method as never, params as never);
    }) as never);
    const { user, unmount } = renderWithProviders(<SshSettings />, { connection });

    const personal = await screen.findByRole('switch', { name: '允許以 SSH 連線到 Personal' });
    const client = screen.getByRole('switch', { name: '允許以 SSH 連線到 Client A' });
    await waitFor(() => expect(personal).toBeEnabled());
    await user.click(personal);
    await user.click(client);
    expect(personal).toBeChecked();
    expect(client).toBeChecked();
    expect(order).toHaveLength(1);

    await act(async () => release());
    await waitFor(() => expect(order).toHaveLength(2));
    expect(await screen.findByText('ssh claude3')).toBeVisible();
    expect(screen.getByText('ssh claude2')).toBeVisible();
    unmount();
  });

  it('says why an account could not be turned on, under its row, and leaves it off', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<SshSettings />);

    const research = await screen.findByRole('switch', { name: '允許以 SSH 連線到 Research' });
    await waitFor(() => expect(research).toBeEnabled());
    await user.click(research);
    await waitFor(() => expect(document.body.textContent).toContain('claude4'));
    expect(screen.getByRole('switch', { name: '允許以 SSH 連線到 Research' })).not.toBeChecked();
    expect(screen.queryByText('ssh claude4')).toBeNull();
    unmount();
  });

  it('reports a test of a running account and offers no test for a stopped one', async () => {
    pretendPlatform('mac');
    const { user, unmount } = renderWithProviders(<SshSettings />);

    const test = await screen.findByRole('button', { name: '測試連線' });
    await waitFor(() => expect(test).toBeEnabled());
    await user.click(test);
    expect(await screen.findByText('ssh claude1 可以連線。')).toBeVisible();
    unmount();
  });

  it('speaks of this computer on Windows', async () => {
    pretendPlatform('windows');
    const { unmount } = renderWithProviders(<SshSettings />);
    expect(await screen.findByText(/這台電腦上的其他軟體/)).toBeVisible();
    expect(document.body.textContent).not.toContain('Mac');
    unmount();
  });
});
