import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CreateAccountArchiveSheet } from './CreateAccountArchiveSheet';
import { ImportAccountArchiveSheet } from './ImportAccountArchiveSheet';

const PASSWORD = 'correct horse battery';
const TITLE = '這個帳號登入的是公司管理的 Claude 帳號';
const HINT = '公司不允許匯出、匯入或在這裡使用這類帳號的副本。如有需要，請洽詢公司。';
const FILE = 'Claude Manager account.cmaccount';

function quiet() {
  return createMockConnection({ live: false, latency: 0 });
}

/** The company's reason, said where the form was, with no way to try the same thing again. */
async function expectReason(dialog: HTMLElement) {
  const reason = await within(dialog).findByRole('alert');
  expect(within(reason).getByRole('heading', { level: 3, name: TITLE })).toBeVisible();
  expect(within(reason).getByText(HINT)).toBeVisible();
  expect(dialog).not.toHaveTextContent('詳細資訊');
  expect(within(dialog).queryByRole('button', { name: '重試' })).toBeNull();
  expect(within(dialog).queryByLabelText('密碼')).toBeNull();
}

describe('exporting a company-managed seat', () => {
  it('says why the copy was refused after packing began, with only a way to close', async () => {
    const connection = quiet();
    const original = connection.client.call.bind(connection.client);
    let creates = 0;
    connection.client.call = ((method: string, params: unknown) => {
      if (method === 'account.archive.create') {
        creates += 1;
        return Promise.reject(
          new DaemonError({
            code: 'account_copy_restricted',
            message: 'the account is signed in to a company seat',
          }),
        );
      }
      return original(method as never, params as never);
    }) as DaemonClient['call'];
    const closed = vi.fn();
    const { user, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.research} isOpen onOpenChange={closed} />,
      { connection },
    );
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.type(screen.getByLabelText('再輸入一次'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '匯出帳號…' }));
    const dialog = screen.getByRole('dialog');
    await expectReason(dialog);
    expect(within(dialog).queryByRole('button', { name: '匯出帳號…' })).toBeNull();
    expect(within(dialog).queryByLabelText('再輸入一次')).toBeNull();
    const buttons = within(dialog).getAllByRole('button', { name: '關閉' });
    // The header's close button and the footer's, which has the focus.
    expect(buttons).toHaveLength(2);
    await waitFor(() => expect(buttons[1]).toHaveFocus());
    await user.click(buttons[1] as HTMLElement);
    expect(closed).toHaveBeenCalledWith(false);
    expect(creates).toBe(1);
    unmount();
  });

  it('turns to the reason when the account is found to hold such a seat while open', async () => {
    const connection = quiet();
    const closed = vi.fn();
    const { user, unmount } = renderWithProviders(
      <CreateAccountArchiveSheet instanceId={ids.research} isOpen onOpenChange={closed} />,
      { connection },
    );
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    act(() => connection.scenarios.copyRestricted(4, true));
    const dialog = screen.getByRole('dialog');
    await expectReason(dialog);
    const close = within(dialog).getAllByRole('button', { name: '關閉' })[1];
    await waitFor(() => expect(close).toHaveFocus());
    await user.keyboard('{Escape}');
    expect(closed).toHaveBeenCalledWith(false);
    unmount();
  });

  it('is refused by the background service too, before anything is packed', async () => {
    const connection = quiet();
    connection.scenarios.copyRestricted(4, true);
    await expect(
      connection.client.call('account.archive.create', {
        instanceId: ids.research,
        path: '/Users/me/Documents/Research.cmaccount',
        password: PASSWORD,
        overwrite: false,
        withoutBrowser: false,
      }),
    ).rejects.toMatchObject({ apiError: { code: 'account_copy_restricted' } });
    connection.dispose();
  });
});

describe('importing a copy of a company-managed seat', () => {
  it('says why at the password step and offers another file', async () => {
    const connection = quiet();
    connection.scenarios.seatArchive('inspect');
    const closed = vi.fn();
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={closed} />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    const dialog = screen.getByRole('dialog');
    await expectReason(dialog);
    expect(dialog).not.toHaveTextContent('密碼不正確');
    // The file stays in view, and every way out is there.
    expect(within(dialog).getByText(FILE)).toBeVisible();
    expect(within(dialog).queryByRole('button', { name: '繼續' })).toBeNull();
    const another = within(dialog).getByRole('button', { name: '選擇其他檔案…' });
    await waitFor(() => expect(another).toHaveFocus());
    expect(within(dialog).getAllByRole('button', { name: '關閉' })).toHaveLength(2);

    connection.scenarios.seatArchive(null);
    await user.click(another);
    expect(await within(dialog).findByLabelText('密碼')).toHaveValue('');
    expect(within(dialog).queryByRole('alert')).toBeNull();
    expect(within(dialog).getByRole('button', { name: '繼續' })).toBeVisible();
    expect(closed).not.toHaveBeenCalled();
    unmount();
  });

  it('says why when the import itself is refused, and closes from there', async () => {
    const connection = quiet();
    connection.scenarios.seatArchive('import');
    const closed = vi.fn();
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={closed} />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '選擇檔案…' }));
    await user.type(await screen.findByLabelText('密碼'), PASSWORD);
    await user.click(screen.getByRole('button', { name: '繼續' }));
    await user.click(await screen.findByRole('button', { name: '匯入帳號' }));
    const dialog = screen.getByRole('dialog');
    await expectReason(dialog);
    // What the file held no longer matters.
    expect(within(dialog).queryByText('沙箱磁碟與帳號資料')).toBeNull();
    expect(within(dialog).queryByRole('button', { name: '匯入帳號' })).toBeNull();
    const buttons = within(dialog).getAllByRole('button', { name: '關閉' });
    await user.click(buttons[1] as HTMLElement);
    expect(closed).toHaveBeenCalledWith(false);
    unmount();
  });

  it('reads in the interface language', async () => {
    const connection = quiet();
    connection.scenarios.seatArchive('inspect');
    const { user, unmount } = renderWithProviders(
      <ImportAccountArchiveSheet isOpen onOpenChange={vi.fn()} />,
      { connection, language: 'en' },
    );
    await user.click(await screen.findByRole('button', { name: 'Choose file…' }));
    await user.type(await screen.findByLabelText('Password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    const reason = await screen.findByRole('alert');
    expect(
      within(reason).getByRole('heading', {
        name: 'This account is signed in to a company-managed Claude account',
      }),
    ).toBeVisible();
    expect(
      within(reason).getByText(
        'Your company doesn’t allow copies of these accounts to be exported, imported or used here. If you need one, ask your company.',
      ),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: 'Choose another file…' })).toBeVisible();
    unmount();
  });
});
