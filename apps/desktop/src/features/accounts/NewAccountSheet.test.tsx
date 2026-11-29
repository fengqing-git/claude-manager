import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NewAccountSheet } from './NewAccountSheet';

async function openSheet() {
  const onOpenChange = vi.fn();
  const view = renderWithProviders(<NewAccountSheet isOpen onOpenChange={onOpenChange} />);
  const sheet = await screen.findByRole('dialog', { name: '新增帳號' });
  return { ...view, sheet, onOpenChange };
}

async function chooseAddProxy(user: ReturnType<typeof renderWithProviders>['user']) {
  await user.click(screen.getByRole('button', { name: /代理伺服器$/ }));
  await user.click(await screen.findByRole('option', { name: '新增代理伺服器…' }));
  const dialogs = await screen.findAllByRole('dialog');
  const editor = dialogs.at(-1);
  if (!editor || editor.textContent?.includes('建立帳號')) throw new Error('no proxy editor');
  return editor;
}

describe('NewAccountSheet', () => {
  it('keeps the draft while a proxy is added, then selects the new proxy', async () => {
    const { user, sheet, onOpenChange, unmount } = await openSheet();
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Side Project');
    await user.click(within(sheet).getByRole('radio', { name: '青色' }));

    const editor = await chooseAddProxy(user);
    await user.type(within(editor).getByRole('textbox', { name: '名稱' }), 'Lisbon');
    await user.type(within(editor).getByRole('textbox', { name: '位址' }), '198.51.100.9');
    await user.click(within(editor).getByRole('button', { name: '新增' }));

    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(within(sheet).getByRole('textbox', { name: '名稱' })).toHaveValue('Side Project');
    expect(within(sheet).getByRole('radio', { name: '青色' })).toBeChecked();
    expect(within(sheet).getByRole('button', { name: /代理伺服器$/ })).toHaveTextContent('Lisbon');
    unmount();
  });

  it('comes back unchanged when adding a proxy is cancelled', async () => {
    const { user, sheet, unmount } = await openSheet();
    const proxy = within(sheet).getByRole('button', { name: /代理伺服器$/ });
    // The suggested proxy appears once the proxies have loaded.
    await waitFor(() => expect(proxy.textContent).not.toMatch(/^$|還沒有代理伺服器/));
    const before = proxy.textContent;
    await user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'Side Project');

    const editor = await chooseAddProxy(user);
    await user.click(within(editor).getByRole('button', { name: '取消' }));

    await waitFor(() => expect(screen.getAllByRole('dialog')).toHaveLength(1));
    expect(within(sheet).getByRole('textbox', { name: '名稱' })).toHaveValue('Side Project');
    expect(proxy).toHaveTextContent(before ?? '');
    unmount();
  });
});
