import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CreateBackupSheet } from './CreateBackupSheet';
import { RestoreBackupSheet } from './RestoreBackupSheet';

const PASSWORD = 'correct horse battery';

describe('CreateBackupSheet', () => {
  it('asks for at least 12 characters', async () => {
    const { user, unmount } = renderWithProviders(
      <CreateBackupSheet isOpen onOpenChange={vi.fn()} />,
    );
    await user.type(await screen.findByLabelText('備份密碼'), 'short pass1');
    await user.type(screen.getByLabelText('再輸入一次'), 'short pass1');
    await user.click(screen.getByRole('button', { name: '儲存…' }));
    expect(await screen.findByText('備份密碼至少要 12 個字元。')).toBeInTheDocument();
    unmount();
  });

  it('asks before replacing a backup file that already exists', async () => {
    const onOpenChange = vi.fn();
    const { user, connection, unmount } = renderWithProviders(
      <CreateBackupSheet isOpen onOpenChange={onOpenChange} />,
    );
    // Today's backup was already saved once, outside the save panel's knowledge.
    const destination = await connection.host.chooseBackupDestination('x.cmbackup');
    const today = `Claude Manager ${new Date().toISOString().slice(0, 10)}.cmbackup`;
    const existing = destination?.path.replace('x.cmbackup', today) ?? '';
    await connection.client.call('backup.create', { path: existing, password: PASSWORD });

    await user.type(await screen.findByLabelText('備份密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '儲存…' }));
    expect(await screen.findByText(`「${today}」已經存在`, {}, { timeout: 4000 })).toBeVisible();
    expect(onOpenChange).not.toHaveBeenCalled();

    await user.click(screen.getByRole('button', { name: '取代' }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false), { timeout: 4000 });
    unmount();
  });
});

describe('RestoreBackupSheet', () => {
  it('explains that running accounts must stop first, with a button that does it', async () => {
    const { user, unmount } = renderWithProviders(
      <RestoreBackupSheet isOpen onOpenChange={vi.fn()} />,
    );
    expect(await screen.findByText('尚未選擇')).toBeVisible();
    expect(screen.getByRole('button', { name: '下一步' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '選擇備份檔…' }));
    await user.type(await screen.findByLabelText('備份密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '下一步' }));
    const preview = await screen.findByRole('region', { name: '這份備份包含' }, { timeout: 4000 });
    expect(within(preview).getByText(/^4 個帳號：/)).toBeVisible();
    expect(
      within(preview).getByText('相同的項目會更新，備份裡沒有的東西不會被刪除。'),
    ).toBeVisible();

    await user.click(screen.getByRole('button', { name: '還原' }));
    expect(await screen.findByText('還原前要先停止所有帳號', {}, { timeout: 4000 })).toBeVisible();
    expect(screen.getByRole('button', { name: '停止所有帳號並重試' })).toBeVisible();
    unmount();
  });

  it('points to the shared folders that need a look once restored', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <RestoreBackupSheet isOpen onOpenChange={vi.fn()} />,
    );
    const instances = await connection.client.call('instance.list', null);
    await Promise.all(
      instances.map(({ instance }) =>
        connection.client.call('instance.stop', { instance: instance.id, force: true }),
      ),
    );
    await user.click(await screen.findByRole('button', { name: '選擇備份檔…' }));
    await user.type(await screen.findByLabelText('備份密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '下一步' }));
    await user.click(await screen.findByRole('button', { name: '還原' }, { timeout: 4000 }));
    const toasts = await screen.findByRole('region', { name: '通知' });
    expect(
      await within(toasts).findByText(/個共用資料夾需要處理/, {}, { timeout: 6000 }),
    ).toBeVisible();
    expect(within(toasts).getByRole('button', { name: '查看共用資料夾' })).toBeVisible();
    unmount();
  });

  it('says when every account only reads a restored folder', async () => {
    const { user, connection, unmount } = renderWithProviders(
      <RestoreBackupSheet isOpen onOpenChange={vi.fn()} />,
    );
    const { client } = connection;
    const instances = await client.call('instance.list', null);
    await Promise.all(
      instances.map(({ instance }) =>
        client.call('instance.stop', { instance: instance.id, force: true }),
      ),
    );
    // Only folders that work, one of which nobody may change.
    const folders = await client.call('folder.list', null);
    for (const folder of folders.filter((candidate) => candidate.state !== 'ok')) {
      await client.call('folder.remove', { id: folder.id });
    }
    const papers = folders.find((folder) => folder.path.endsWith('/papers'));
    if (!papers) throw new Error('no papers folder');
    await client.call('folder.setReadOnly', {
      id: papers.id,
      instance: papers.instances[0] ?? '',
      readOnly: true,
    });

    await user.click(await screen.findByRole('button', { name: '選擇備份檔…' }));
    await user.type(await screen.findByLabelText('備份密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '下一步' }));
    await user.click(await screen.findByRole('button', { name: '還原' }, { timeout: 4000 }));
    const toasts = await screen.findByRole('region', { name: '通知' });
    const text = await within(toasts).findByText(
      '有 1 個共用資料夾目前所有帳號都只能讀取，需要時可以到「共用資料夾」開放修改。',
      {},
      { timeout: 6000 },
    );
    expect(text).toBeVisible();
    const toast = text.closest<HTMLElement>('[role="alertdialog"]');
    if (!toast) throw new Error('no toast');
    expect(within(toast).getByRole('button', { name: '查看共用資料夾' })).toBeVisible();
    unmount();
  });
});
