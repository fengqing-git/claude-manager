import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { HOME } from '@/ipc/mock/fixtures';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ShareFolderSheet } from './ShareFolderSheet';

const PATH = `${HOME}/Projects/site`;

describe('ShareFolderSheet', () => {
  it('shares a folder that every account checked can change, with no one to pick', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = vi.spyOn(connection.client, 'call');
    const onOpenChange = vi.fn();
    const { user, unmount } = renderWithProviders(
      <ShareFolderSheet isOpen onOpenChange={onOpenChange} path={PATH} />,
      { connection },
    );
    const sheet = await screen.findByRole('dialog', { name: '共用資料夾' });
    const hint =
      '新加入的帳號都可以修改這個資料夾；之後可以在資料夾的設定裡，把個別帳號改成只能讀取。';
    expect(await within(sheet).findByText(hint)).toBeVisible();
    // Nothing to pick: the old "who may change it" menu is gone.
    expect(within(sheet).queryByRole('button', { name: /可以修改/ })).toBeNull();

    for (const name of ['Personal', 'Client A', 'Research']) {
      await user.click(within(sheet).getByRole('checkbox', { name: new RegExp(name) }));
    }
    expect(within(sheet).queryByText(hint)).toBeNull();
    await user.click(within(sheet).getByRole('checkbox', { name: /Research/ }));
    expect(within(sheet).getByText(hint)).toBeVisible();

    await user.click(within(sheet).getByRole('button', { name: '共用' }));
    await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
    expect(call).toHaveBeenCalledWith('folder.add', {
      path: PATH,
      instances: [ids.work, ids.research],
      replace: undefined,
    });
    expect(call.mock.calls.map(([method]) => method)).not.toContain('folder.setReadOnly');
    const shared = (await connection.client.call('folder.list', null)).find(
      (folder) => folder.path === PATH,
    );
    expect(shared?.readOnly).toEqual([]);
    unmount();
  });
});
