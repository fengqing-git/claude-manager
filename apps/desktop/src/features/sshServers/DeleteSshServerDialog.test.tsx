import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { sshIds } from '@/ipc/mock/sshServers';
import type { SshServer } from '@/ipc/types';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DeleteSshServerDialog } from './DeleteSshServerDialog';

async function serverOf(id: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const servers = await connection.client.call('sshServer.list', null);
  const server = servers.find((entry) => entry.id === id) as SshServer;
  return { connection, server };
}

describe('deleting an SSH server', () => {
  it('confirms, says the secret goes too, and removes it', async () => {
    pretendPlatform('mac');
    const { connection, server } = await serverOf(sshIds.staging);
    let open = true;
    const { user, unmount } = renderWithProviders(
      <DeleteSshServerDialog server={server} isOpen onOpenChange={(next) => (open = next)} />,
      { connection },
    );
    const dialog = await screen.findByRole('alertdialog', {
      name: '刪除 SSH 伺服器「staging」？',
    });
    expect(
      within(dialog).getByText('鑰匙圈裡的密碼或私鑰會一起刪除，帳號將無法再使用它。'),
    ).toBeVisible();
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: '刪除' }));
    expect(await screen.findByText('已刪除 SSH 伺服器「staging」。')).toBeVisible();
    await waitFor(() => expect(open).toBe(false));
    const left = await connection.client.call('sshServer.list', null);
    expect(left.some((entry) => entry.id === sshIds.staging)).toBe(false);
    unmount();
  });

  it('names Windows’ own store on Windows', async () => {
    pretendPlatform('windows');
    const { connection, server } = await serverOf(sshIds.staging);
    const { unmount } = renderWithProviders(
      <DeleteSshServerDialog server={server} isOpen onOpenChange={() => {}} />,
      { connection },
    );
    expect(await screen.findByText(/^Windows 認證管理員裡的密碼或私鑰/)).toBeVisible();
    unmount();
    pretendPlatform('mac');
  });

  it('lists the servers that jump through it instead, each a way to its settings', async () => {
    const { connection, server } = await serverOf(sshIds.bastion);
    const { user, unmount } = renderWithProviders(
      <DeleteSshServerDialog server={server} isOpen onOpenChange={() => {}} />,
      { connection },
    );
    const dialog = await screen.findByRole('alertdialog', {
      name: '還有伺服器經「bastion」連線',
    });
    expect(within(dialog).getByText('先修改這些伺服器的連線路徑，再刪除。')).toBeVisible();
    expect(within(dialog).getByText('postgres@10.0.1.20:22')).toBeVisible();
    expect(within(dialog).queryByRole('button', { name: '刪除' })).toBeNull();
    await user.click(within(dialog).getByRole('link', { name: '編輯「prod-web」' }));
    expect(await screen.findByRole('dialog', { name: '編輯「prod-web」' })).toBeVisible();
    unmount();
  });
});
