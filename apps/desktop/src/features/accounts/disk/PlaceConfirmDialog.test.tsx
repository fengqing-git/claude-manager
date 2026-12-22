import { screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { DiskFolderCheck } from '@/ipc/types';
import { T7_CHECK } from '@/test/disks';
import { pretendPlatform } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PlaceConfirmDialog } from './PlaceConfirmDialog';

async function show(check: DiskFolderCheck) {
  const onConfirm = vi.fn();
  const onOpenChange = vi.fn();
  const view = renderWithProviders(
    <PlaceConfirmDialog
      isOpen
      onOpenChange={onOpenChange}
      check={check}
      isPending={false}
      onConfirm={onConfirm}
    />,
  );
  const dialog = await screen.findByRole('alertdialog', { name: '要把沙箱放在「T7」上嗎？' });
  return { ...view, dialog, onConfirm, onOpenChange };
}

describe('asking before sandboxes go to a place', () => {
  it('says what to know about an external disk, with the safe answer first', async () => {
    pretendPlatform('mac');
    const { user, dialog, onConfirm, onOpenChange, unmount } = await show(T7_CHECK);
    expect(within(dialog).getByText('拔掉這個磁碟時，放在上面的帳號無法啟動。')).toBeVisible();
    expect(within(dialog).queryByText(/沒有加密/)).toBeNull();
    expect(dialog).toHaveAccessibleDescription(/拔掉這個磁碟時/);
    expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus();

    await user.keyboard('{Enter}');
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onConfirm).not.toHaveBeenCalled();
    unmount();
  });

  it('adds that a disk is not encrypted, and hands the choice on', async () => {
    pretendPlatform('mac');
    const { user, dialog, onConfirm, unmount } = await show({ ...T7_CHECK, isEncrypted: false });
    expect(
      within(dialog).getByText('這個磁碟沒有加密，拿到它的人能讀取、也能修改沙箱裡的內容。'),
    ).toBeVisible();
    await user.click(within(dialog).getByRole('button', { name: '使用這個位置' }));
    expect(onConfirm).toHaveBeenCalledOnce();
    unmount();
  });
});
