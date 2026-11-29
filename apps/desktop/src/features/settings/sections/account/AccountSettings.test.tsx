import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DaemonClient } from '@/ipc/client';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import type { MockAuthScenario } from '@/ipc/mock/auth/mockAuth';
import { queryKeys } from '@/ipc/queryKeys';
import type { AuthStatus } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountSettings } from './AccountSettings';

vi.mock('./exportAvatar', () => ({
  exportAvatar: vi.fn(async () => ({ image: 'aGVsbG8=', mime: 'image/png' })),
}));

async function setUp(...scenarios: MockAuthScenario[]) {
  const connection = createMockConnection({ live: false, latency: 0 });
  await connection.client.call('auth.status', null);
  for (const scenario of scenarios) connection.scenarios.auth(scenario);
  const view = renderWithProviders(<AccountSettings />, { connection });
  await screen.findByText('Zoe');
  const status = () => view.queryClient.getQueryData<AuthStatus>(queryKeys.auth);
  return { ...view, status };
}

function picture(name: string, type: string, size = 2048): File {
  const file = new File(['x'], name, { type });
  Object.defineProperty(file, 'size', { value: size });
  return file;
}

beforeEach(() => {
  URL.createObjectURL = vi.fn(() => 'blob:picture');
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => vi.clearAllMocks());

describe('AccountSettings', () => {
  it('shows who is signed in and the way out, and nothing else', async () => {
    const { container, unmount } = await setUp();
    expect(screen.getByText('Zoe')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '更換頭像' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '登出…' })).toBeInTheDocument();
    expect(container).not.toHaveTextContent(/方案|到期|禮品卡|兌換/);
    expect(screen.queryAllByRole('textbox')).toHaveLength(0);
    unmount();
  });

  it('edits the username in place', async () => {
    const { user, status, unmount } = await setUp();
    await user.click(screen.getByRole('button', { name: '編輯使用者名稱' }));
    const field = screen.getByRole('textbox', { name: '使用者名稱' });
    expect(field).toHaveFocus();
    await user.clear(field);
    await user.click(screen.getByRole('button', { name: '儲存' }));
    expect(screen.getByText('請輸入使用者名稱')).toBeInTheDocument();

    await user.type(field, 'x'.repeat(33));
    expect(screen.getByText('最多 32 個字')).toBeInTheDocument();
    await user.clear(field);
    await user.type(field, '  Ada Wong {Enter}');
    await waitFor(() => expect(status()?.user?.username).toBe('Ada Wong'));
    expect(screen.getByText('Ada Wong')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '編輯使用者名稱' })).toHaveFocus(),
    );

    await user.click(screen.getByRole('button', { name: '編輯使用者名稱' }));
    await user.type(screen.getByRole('textbox', { name: '使用者名稱' }), 'zzz{Escape}');
    expect(screen.queryByRole('textbox', { name: '使用者名稱' })).toBeNull();
    expect(status()?.user?.username).toBe('Ada Wong');
    unmount();
  });

  it('frames a chosen picture and saves it as the avatar, or removes it', async () => {
    const { user, status, container, unmount } = await setUp();
    const input = container.ownerDocument.querySelector<HTMLInputElement>('input[type="file"]');
    if (!input) throw new Error('no file input');

    await user.upload(input, picture('cat.png', 'image/png'));
    const sheet = await screen.findByRole('dialog', { name: '調整頭像' });
    // A person's picture is round, unlike an account's.
    expect(sheet.querySelector('[data-shape="circle"]')).not.toBeNull();
    const save = within(sheet).getByRole('button', { name: '儲存' });
    expect(save).toBeDisabled();
    const image = sheet.querySelector('img');
    if (!image) throw new Error('no picture');
    Object.defineProperty(image, 'naturalWidth', { value: 800 });
    Object.defineProperty(image, 'naturalHeight', { value: 600 });
    fireEvent.load(image);
    expect(within(sheet).getByRole('slider', { name: '縮放' })).toHaveValue('1');
    await user.click(within(sheet).getByRole('button', { name: '放大' }));
    expect(within(sheet).getByRole('slider', { name: '縮放' })).toHaveValue('1.2');

    await user.click(save);
    await waitFor(() => expect(status()?.user?.avatar).toBe('data:image/png;base64,aGVsbG8='));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '調整頭像' })).toBeNull());

    await user.click(screen.getByRole('button', { name: '更換頭像' }));
    await user.click(await screen.findByRole('menuitem', { name: '移除頭像' }));
    await waitFor(() => expect(status()?.user?.avatar).toBeUndefined());
    unmount();
  });

  it('refuses pictures the server would not take, before reading them', async () => {
    const { container, unmount } = await setUp();
    const input = container.ownerDocument.querySelector<HTMLInputElement>('input[type="file"]');
    if (!input) throw new Error('no file input');
    // The open panel only offers what `accept` lists; a picture can still arrive otherwise.
    fireEvent.change(input, { target: { files: [picture('cat.gif', 'image/gif')] } });
    expect(await screen.findByText('無法使用這張圖片')).toBeInTheDocument();
    fireEvent.change(input, {
      target: { files: [picture('huge.png', 'image/png', 6 * 1024 * 1024)] },
    });
    expect(screen.queryByRole('dialog', { name: '調整頭像' })).toBeNull();
    unmount();
  });

  it('asks before signing out, saying which accounts will stop', async () => {
    const { user, unmount } = await setUp();
    await user.click(screen.getByRole('button', { name: '登出…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要登出嗎？' });
    // Work and Personal run, Client A is starting.
    expect(dialog).toHaveTextContent('有 3 個帳號正在執行，登出後會停止。');
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    unmount();
  });
});

/** The rows of the group titled `title`. */
function rowsOf(title: string): string[] {
  const group = screen.getByRole('region', { name: title });
  return within(group)
    .getAllByRole('listitem')
    .map((row) => row.textContent ?? '');
}

describe('passkeys', () => {
  it('lists each with when it was made and last used', async () => {
    const { unmount } = await setUp();
    await screen.findByText('iCloud Keychain');
    const rows = rowsOf('Passkey');
    expect(rows).toHaveLength(2);
    expect(rows[0]).toMatch(/^iCloud Keychain\d{4}年\d+月\d+日建立 · .+使用過$/);
    expect(rows[1]).toMatch(/^1Password\d{4}年\d+月\d+日建立 · 還沒用過$/);
    unmount();
  });

  it('adds one in the browser, and shows it once it is there', async () => {
    const { user, connection, unmount } = await setUp();
    const opened = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
    await screen.findByText('iCloud Keychain');
    await user.click(screen.getByRole('button', { name: '新增 Passkey' }));
    await waitFor(() => expect(opened).toHaveBeenCalledTimes(1));
    expect(new URL(opened.mock.calls[0]?.[0] ?? '').searchParams.get('purpose')).toBe('passkey');
    expect(screen.getByText('請在瀏覽器完成新增，完成後會出現在這裡。')).toBeInTheDocument();

    // Coming back to the window reads the list again; nothing else says it changed.
    await new Promise((resolve) => setTimeout(resolve, 60));
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(await screen.findByText('Google Password Manager')).toBeInTheDocument();
    expect(await screen.findByText('已新增 Passkey')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.queryByText('請在瀏覽器完成新增，完成後會出現在這裡。')).toBeNull(),
    );
    unmount();
  });

  it('removes one after saying what that does, then focuses adding one', async () => {
    const { user, connection, unmount } = await setUp();
    await screen.findByText('1Password');
    await user.click(screen.getByRole('button', { name: '移除「1Password」…' }));
    const dialog = await screen.findByRole('alertdialog', { name: '要移除「1Password」嗎？' });
    expect(dialog).toHaveTextContent('移除後就不能再用它登入。');
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: '移除' }));

    await waitFor(() =>
      expect(screen.queryByRole('alertdialog', { name: '要移除「1Password」嗎？' })).toBeNull(),
    );
    expect(await screen.findByText('已移除「1Password」')).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText('1Password')).toBeNull());
    const left = await connection.client.call('auth.passkeys', null);
    expect(left.map((passkey) => passkey.name)).toEqual(['iCloud Keychain']);
    await waitFor(() => expect(screen.getByRole('button', { name: '新增 Passkey' })).toHaveFocus());
    unmount();
  });

  it('says there are none yet, with adding one as the way on', async () => {
    const { unmount } = await setUp('passkeysEmpty');
    expect(await screen.findByRole('heading', { name: '還沒有 Passkey' })).toBeInTheDocument();
    expect(screen.getByText('會在瀏覽器裡新增，只要幾秒鐘。')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '新增 Passkey' })).toBeInTheDocument();
    unmount();
  });

  it('says it could not read them, and reads them again on request', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    let isOffline = true;
    vi.spyOn(connection.client, 'call').mockImplementation(((method: MethodName, params: never) => {
      if (method === 'auth.passkeys' && isOffline) {
        return Promise.reject(new DaemonError(apiError('server_unreachable', 'offline')));
      }
      return call(method, params);
    }) as DaemonClient['call']);
    const { user, unmount } = renderWithProviders(<AccountSettings />, { connection });
    // After the one quiet retry.
    expect(
      await screen.findByRole('heading', { name: '無法讀取 Passkey' }, { timeout: 4000 }),
    ).toBeInTheDocument();
    expect(screen.getByText('連不上 Claude Manager 伺服器')).toBeInTheDocument();
    isOffline = false;
    await user.click(screen.getByRole('button', { name: '重試' }));
    expect(await screen.findByText('iCloud Keychain')).toBeInTheDocument();
    unmount();
  });

  it('are not there on a server without them, and neither are linked accounts', async () => {
    const { unmount } = await setUp('webSignInUnknown');
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(screen.queryByRole('region', { name: 'Passkey' })).toBeNull();
    expect(screen.queryByRole('region', { name: '已連結的帳戶' })).toBeNull();
    expect(screen.getByRole('button', { name: '登出…' })).toBeInTheDocument();
    unmount();
  });
});

describe('linked accounts', () => {
  it('lists the GitHub and Google accounts signed in with, to read only', async () => {
    const { unmount } = await setUp();
    const group = await screen.findByRole('region', { name: '已連結的帳戶' });
    expect(rowsOf('已連結的帳戶')).toEqual([
      expect.stringMatching(/^zoe@example\.comGitHub · \d{4}年\d+月\d+日連結$/),
    ]);
    expect(within(group).queryAllByRole('button')).toHaveLength(0);
    unmount();
  });
});
