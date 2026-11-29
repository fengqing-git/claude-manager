import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { ApiError } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewAccountSheet } from '../NewAccountSheet';

async function openSheet(refusal?: ApiError) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (refusal) {
    const native = connection.client.call.bind(connection.client);
    connection.client.call = ((method, params) =>
      method === 'instance.create'
        ? Promise.reject(new DaemonError(refusal))
        : native(method, params)) as typeof connection.client.call;
  }
  const call = vi.spyOn(connection.client, 'call');
  const view = renderWithProviders(<NewAccountSheet isOpen onOpenChange={vi.fn()} />, {
    connection,
  });
  const sheet = await screen.findByRole('dialog', { name: '新增帳號' });
  await view.user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Pinned');
  await view.user.click(within(sheet).getByRole('button', { name: '進階' }));
  return { ...view, sheet, call };
}

const versionChoice = (sheet: HTMLElement) =>
  within(sheet).getByRole('button', { name: /Claude Code 版本$/ });
const versionField = (sheet: HTMLElement) =>
  within(sheet).getByRole('textbox', { name: '版本號碼' });
const createButton = (sheet: HTMLElement) =>
  within(sheet).getByRole('button', { name: '建立帳號' });

function createParams(call: Awaited<ReturnType<typeof openSheet>>['call']) {
  const found = call.mock.calls.find(([method]) => method === 'instance.create');
  return found?.[1] as Record<string, unknown> | undefined;
}

describe('the new account’s Claude Code version', () => {
  it('follows the latest release unless asked, and sends nothing for it', async () => {
    const { user, sheet, call, unmount } = await openSheet();
    expect(versionChoice(sheet)).toHaveTextContent('最新版（自動更新）');
    expect(within(sheet).queryByRole('textbox', { name: '版本號碼' })).toBeNull();
    expect(within(sheet).queryByText('指定的版本會固定，不會自動更新')).toBeNull();

    await user.click(createButton(sheet));
    await waitFor(() => expect(createParams(call)).toBeDefined());
    expect(createParams(call)).not.toHaveProperty('claudeVersion');
    unmount();
  });

  it('asks for the version once 指定版本 is picked, and holds the account to it', async () => {
    const { user, sheet, call, unmount } = await openSheet();
    await user.click(versionChoice(sheet));
    await user.click(await screen.findByRole('option', { name: '指定版本' }));

    const field = versionField(sheet);
    // The newest version the running accounts report, as an example.
    expect(field).toHaveAttribute('placeholder', '2.1.331');
    expect(field).toHaveAccessibleDescription(
      '指定的版本會固定，不會自動更新；桌面版的 Code 分頁用自己的一份，不受影響',
    );

    // Left empty, the version is asked for, even with 「進階」 closed over it.
    await user.click(within(sheet).getByRole('button', { name: '進階' }));
    expect(within(sheet).queryByRole('textbox', { name: '版本號碼' })).toBeNull();
    await user.click(createButton(sheet));
    expect(await within(sheet).findByText('請輸入版本號碼。')).toBeVisible();
    expect(createParams(call)).toBeUndefined();
    expect(createButton(sheet)).toBeDisabled();

    await user.type(versionField(sheet), ' 2.1.330 ');
    expect(createButton(sheet)).toBeEnabled();
    await user.click(createButton(sheet));
    await waitFor(() => expect(createParams(call)).toBeDefined());
    expect(createParams(call)).toMatchObject({ name: 'Pinned', claudeVersion: '2.1.330' });
    unmount();
  });

  it('explains a version that is no version, or too old, where it was typed', async () => {
    const { user, sheet, call, unmount } = await openSheet();
    await user.click(versionChoice(sheet));
    await user.click(await screen.findByRole('option', { name: '指定版本' }));
    const field = versionField(sheet);

    // Nothing is said while typing, only once the field is left.
    await user.type(field, '2.1');
    expect(within(sheet).queryByText('請輸入像 2.1.325 這樣的版本號碼。')).toBeNull();
    await user.tab();
    expect(within(sheet).getByText('請輸入像 2.1.325 這樣的版本號碼。')).toBeVisible();
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(createButton(sheet)).toBeDisabled();

    await user.clear(field);
    await user.type(field, '2.1.300');
    expect(within(sheet).getByText('版本太舊，最低支援 2.1.325。')).toBeVisible();
    expect(createButton(sheet)).toBeDisabled();

    // Enter submits the form, which refuses the version instead of sending it.
    await user.type(field, '{Enter}');
    expect(createParams(call)).toBeUndefined();

    // Going back to the latest leaves the problem behind.
    await user.click(versionChoice(sheet));
    await user.click(await screen.findByRole('option', { name: '最新版（自動更新）' }));
    expect(within(sheet).queryByText(/太舊/)).toBeNull();
    expect(createButton(sheet)).toBeEnabled();
    unmount();
  });

  it('shows the daemon’s refusal on the field', async () => {
    const { user, sheet, unmount } = await openSheet(
      apiError('claude_version_too_old', 'too old', { version: '2.1.330', minimum: '2.1.331' }),
    );
    await user.click(versionChoice(sheet));
    await user.click(await screen.findByRole('option', { name: '指定版本' }));
    await user.type(versionField(sheet), '2.1.330');
    await user.click(createButton(sheet));
    expect(await within(sheet).findByText('版本太舊，最低支援 2.1.331。')).toBeVisible();
    unmount();
  });
});
